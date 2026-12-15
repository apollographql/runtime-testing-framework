use crate::{
    StableSource,
    checks::duplicate_keys,
    formats::{Error, Result},
    templating::{self, Scalar, interpolate_variables},
};
use itertools::Itertools;
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use std::{
    cmp::max,
    collections::HashMap,
    mem::{self, Discriminant},
};

/// The variables and dimensions of a test plan that expand into its executions.
#[derive(Debug, Default, Clone, PartialEq, Deserialize, Serialize, JsonSchema)]
pub struct Executions {
    /// Template for each execution's name, which also names its output directory. Uses
    /// `${variable}` substitution. Defaults to `execution_<n>`.
    #[serde(default)]
    pub name_template: Option<String>,

    /// Variables that have the same value in every execution.
    #[serde(default)]
    pub variables: HashMap<String, Scalar>,

    /// Variables with a list of values. Each combination of one value from every dimension is a
    /// separate execution.
    #[serde(default)]
    pub matrix_dimensions: HashMap<String, Vec<Scalar>>,

    /// Named groups of entries, where each entry sets several variables together. Every entry is
    /// combined with every matrix combination, so a group of N entries multiplies the number of
    /// executions by N.
    ///
    /// Every entry in a group must set the same variables with the same types, and no two groups
    /// may set the same variable.
    #[serde(default)]
    pub compound_dimensions: HashMap<String, Vec<HashMap<String, Scalar>>>,
}

impl Executions {
    pub fn has_dimensions(&self) -> bool {
        !self.matrix_dimensions.is_empty() || !self.compound_dimensions.is_empty()
    }

    /// Every variable name available to templating: shared variables, matrix dimensions and
    /// compound group members.
    pub fn variable_names(&self) -> impl Iterator<Item = &String> {
        self.variables.keys().chain(self.dimension_variable_names())
    }

    /// The variable names whose values can differ between executions.
    pub fn dimension_variable_names(&self) -> impl Iterator<Item = &String> {
        self.matrix_dimensions
            .keys()
            .chain(self.compound_member_names())
    }

    /// The variable names defined by compound groups. Validation requires every entry in a group to
    /// share the same keys, so only the first entry is read.
    pub fn compound_member_names(&self) -> impl Iterator<Item = &String> {
        self.compound_dimensions
            .values()
            .flat_map(|entries| entries.iter().take(1).flat_map(|m| m.keys()))
    }

    /// The number of executions this config expands into.
    pub fn n_executions(&self) -> usize {
        self.matrix_dimensions
            .iter()
            .fold(1, |n, (_, vals)| n * vals.len())
            * self
                .compound_dimensions
                .iter()
                .fold(1, |n, (_, vals)| n * max(1, vals.len()))
    }

    /// The choice of ordering by the map key here is arbitrary but it is easy to document and
    /// quickly check by hand for users when needed.
    fn sorted_dimensions(&self) -> Vec<(&String, &Vec<Scalar>)> {
        let mut pairs: Vec<_> = self.matrix_dimensions.iter().collect();
        pairs.sort_unstable_by_key(|(k1, _)| *k1);

        pairs
    }

    fn sorted_compound(&self) -> Vec<(&String, &Vec<HashMap<String, Scalar>>)> {
        let mut pairs: Vec<_> = self.compound_dimensions.iter().collect();
        pairs.sort_unstable_by_key(|(k1, _)| *k1);

        pairs
    }

    /// We expand out matrix variables as a cartesean product over all possible sets of variables we can
    /// obtain when combined with any scalar variables we have.
    ///
    /// The ordering for the expanded dimensions is defined as first being by the ascii-betical
    /// sort of the base dimension keys, followed by the user provided ordering of each dimension's
    /// variables, followed by the ascii-betical sort of compound group names, followed by the user
    /// provided ordering of each compound group's entries.
    ///
    /// When generating execution names from a user provided template we validate the template
    /// itself and also ensure that the generated names are unique.
    pub fn try_expand(&self) -> Result<Vec<(String, HashMap<String, Scalar>)>> {
        if let Some(name_template) = &self.name_template
            && name_template.contains("{{")
        {
            return Err(Error::DoubleBraceNameTemplate {
                name_template: name_template.clone(),
            });
        }

        let executions: Vec<_> = self
            .sorted_dimensions()
            .into_iter()
            // For each `k: [v...]` dimension, turn it into an iterator of `(k, v)` pairs.
            .map(|(k, vals)| vals.iter().map(|v| (k.clone(), v.clone())))
            // If `self.dimensions` is empty, the iterator returned by `multi_cartesian_product` will
            // yield a single empty Vec which guarantees that the following flat_map always runs.
            .multi_cartesian_product()
            .flat_map(|dimension_vals| {
                // Merge the variables coming from the TestPlan with the variables for the base dimension
                let mut variables = self.variables.clone();
                variables.extend(dimension_vals);

                self.sorted_compound()
                    .into_iter()
                    .map(|(_, entries)| {
                        // Iterate over a compound group's entries, yielding a single default
                        // (empty) entry if the group itself has none so that it behaves as a no-op
                        // within the cartesian product rather than collapsing it entirely.
                        let mut it = entries.iter().cloned();
                        let first = it.next().unwrap_or_default();

                        std::iter::once(first).chain(it)
                    })
                    .multi_cartesian_product()
                    .map(move |compound_vals| {
                        let mut variables = variables.clone();
                        for entry in compound_vals {
                            variables.extend(entry);
                        }

                        variables
                    })
            })
            // Once we have the expanded dimensions we can enumerate them and generate their output
            // directory names. We have to do this after fully expanding as we allow users to
            // reference any variable in their TestPlan as part of their name template.
            .enumerate()
            .map(|(i, m)| {
                execution_name(self.name_template.as_deref(), &m, i).map(|name| (name, m))
            })
            .collect::<Result<_>>()?;

        // We're not statically guaranteed that the user provided template will produce a unique
        // name for each execution so we check for duplicates and error if we find any.
        let duplicates = duplicate_keys(executions.iter().map(|(name, _)| name.as_str()), |s| s);
        if !duplicates.is_empty() {
            let duplicates: Vec<String> = duplicates.into_iter().map(String::from).collect();
            return Err(Error::NonUniqueMatrixVariantNames { duplicates });
        }

        Ok(executions)
    }

    /// Validate the config before it is expanded: dimensions are well formed, no variable is
    /// defined twice, and every value is within its effective allowed values.
    pub(crate) fn validate(
        &self,
        variable_sources: &HashMap<String, StableSource>,
        effective_allowed: &HashMap<String, Vec<Scalar>>,
        errs: &mut templating::ErrorBuilder,
    ) {
        self.check_allowed_values(variable_sources, effective_allowed, errs);
        self.check_conflicting_keys(errs);
        self.check_dimensions(errs);
    }

    /// Check that all matrix arrays are non-empty and homogeneous, and that every compound group's
    /// entries share the same keys and types.
    fn check_dimensions(&self, errs: &mut templating::ErrorBuilder) {
        for (k, vals) in self.matrix_dimensions.iter() {
            let discriminant = match vals.first() {
                Some(val) => mem::discriminant(val),
                None => {
                    errs.push(
                        templating::ErrorKind::EmptyMatrixVariable,
                        k,
                        &["test_plan".to_string()],
                    );
                    continue;
                }
            };

            if !vals.iter().all(|v| mem::discriminant(v) == discriminant) {
                errs.push(
                    templating::ErrorKind::InconsistentMatrixVariable,
                    k,
                    &["test_plan".to_string()],
                );
            }
        }

        for (name, entries) in self.compound_dimensions.iter() {
            if entries.len() <= 1 {
                continue;
            }

            let expected: HashMap<&String, Discriminant<Scalar>> = entries[0]
                .iter()
                .map(|(k, v)| (k, mem::discriminant(v)))
                .collect();

            for entry in entries.iter().skip(1) {
                let key_types: HashMap<&String, Discriminant<Scalar>> = entry
                    .iter()
                    .map(|(k, v)| (k, mem::discriminant(v)))
                    .collect();
                if key_types != expected {
                    errs.push(
                        templating::ErrorKind::InconsistentMatrixCompound,
                        format!(
                            "compound dimension {name:?} entries must set the same variables with the same types"
                        ),
                        &[
                            "executions".to_string(),
                            "compound_dimensions".to_string(),
                            name.clone(),
                        ],
                    );
                }
            }
        }
    }

    /// Check if we have any conflicts between variables, dimensions and compound groups.
    fn check_conflicting_keys(&self, errs: &mut templating::ErrorBuilder) {
        let conflicting_keys = duplicate_keys(self.variable_names(), |s| s);
        if !conflicting_keys.is_empty() {
            errs.push(
                templating::ErrorKind::ConflictingVariables,
                conflicting_keys.join(", "),
                &["test_plan".to_string()],
            )
        }
    }

    /// `variable_sources` holds the variables set from the CLI, which are named as such in errors.
    fn check_allowed_values(
        &self,
        variable_sources: &HashMap<String, StableSource>,
        effective_allowed: &HashMap<String, Vec<Scalar>>,
        errs: &mut templating::ErrorBuilder,
    ) {
        let mut check = |var_name: &str, value: &Scalar, source: &str, path: Vec<String>| {
            if let Some(allowed) = effective_allowed.get(var_name)
                && !allowed.contains(value)
            {
                errs.push(
                    templating::ErrorKind::ValueNotAllowed,
                    format!(
                        "{source} '{var_name}' has value '{value}' not in allowed: {allowed:?}"
                    ),
                    &path,
                );
            }
        };

        for (name, value) in self.variables.iter() {
            let source = if variable_sources.contains_key(name) {
                "CLI variable"
            } else {
                "test plan variable"
            };
            check(
                name,
                value,
                source,
                vec!["executions".into(), "variables".into(), name.clone()],
            );
        }

        for (name, values) in self.matrix_dimensions.iter() {
            let source = if variable_sources.contains_key(name) {
                "CLI matrix dimension"
            } else {
                "matrix dimension"
            };
            for value in values {
                check(
                    name,
                    value,
                    source,
                    vec![
                        "executions".into(),
                        "matrix_dimensions".into(),
                        name.clone(),
                    ],
                );
            }
        }

        for (group, entries) in self.compound_dimensions.iter() {
            for (idx, entry) in entries.iter().enumerate() {
                for (name, value) in entry.iter() {
                    check(
                        name,
                        value,
                        &format!("compound dimension {group}[{idx}]"),
                        vec![
                            "executions".into(),
                            "compound_dimensions".into(),
                            group.clone(),
                            idx.to_string(),
                            name.clone(),
                        ],
                    );
                }
            }
        }
    }
}

fn execution_name(
    template: Option<&str>,
    variables: &HashMap<String, Scalar>,
    n: usize,
) -> Result<String> {
    let template = match template {
        Some(s) => s,
        None => return Ok(format!("execution_{}", n + 1)),
    };

    interpolate_variables(template, variables)
        .map(|s| slugify(&s))
        .map_err(|unresolved| Error::UnknownMatrixVariantTemplateVariables {
            variables: unresolved,
        })
}

// Replace whitespace and path separators with underscores
fn slugify(s: &str) -> String {
    s.chars()
        .map(|c| match c {
            c if c.is_whitespace() => '_',
            '/' | '\\' => '_',
            c => c,
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use simple_test_case::test_case;

    fn dims<T>(dimensions: &[(&str, &[T])]) -> HashMap<String, Vec<Scalar>>
    where
        T: Copy + Into<Scalar>,
    {
        dimensions
            .iter()
            .map(|(name, vals)| (name.to_string(), vals.iter().map(|t| (*t).into()).collect()))
            .collect()
    }

    fn variable_map(vals: &[(&str, &str)]) -> HashMap<String, Scalar> {
        vals.iter()
            .map(|&(name, val)| (name.to_string(), Scalar::String(val.to_string())))
            .collect()
    }

    fn sorted<'a>(names: impl Iterator<Item = &'a String>) -> Vec<&'a str> {
        names.map(String::as_str).sorted().collect()
    }

    fn executions_with_every_kind_of_variable() -> Executions {
        Executions {
            variables: variable_map(&[("shared", "s")]),
            matrix_dimensions: dims(&[("dim", &["x", "y"])]),
            compound_dimensions: HashMap::from([(
                "group".to_string(),
                vec![
                    variable_map(&[("member", "1")]),
                    variable_map(&[("member", "2")]),
                ],
            )]),
            ..Default::default()
        }
    }

    #[test_case(HashMap::new(), HashMap::new(), false; "no dimensions")]
    #[test_case(dims(&[("a", &[1])]), HashMap::new(), true; "matrix dimensions only")]
    #[test_case(
        HashMap::new(),
        HashMap::from([("group".to_string(), vec![variable_map(&[("a", "1")])])]),
        true;
        "compound dimensions only"
    )]
    #[test]
    fn has_dimensions_ignores_shared_variables(
        matrix_dimensions: HashMap<String, Vec<Scalar>>,
        compound_dimensions: HashMap<String, Vec<HashMap<String, Scalar>>>,
        expected: bool,
    ) {
        let e = Executions {
            variables: variable_map(&[("shared", "s")]),
            matrix_dimensions,
            compound_dimensions,
            ..Default::default()
        };

        assert_eq!(e.has_dimensions(), expected);
    }

    #[test]
    fn variable_names_includes_variables_dimensions_and_compound_members() {
        let e = executions_with_every_kind_of_variable();

        assert_eq!(sorted(e.variable_names()), &["dim", "member", "shared"]);
    }

    #[test]
    fn dimension_variable_names_excludes_shared_variables() {
        let e = executions_with_every_kind_of_variable();

        assert_eq!(sorted(e.dimension_variable_names()), &["dim", "member"]);
    }

    #[test]
    fn compound_member_names_reads_each_group_once() {
        let e = executions_with_every_kind_of_variable();

        assert_eq!(sorted(e.compound_member_names()), &["member"]);
    }

    #[test_case(&[("a", &[1, 2, 3])], 3; "1x3")]
    #[test_case(&[("a", &[1]), ("b", &[2]), ("c", &[3])], 1; "3x1")]
    #[test_case(&[("a", &[1, 2]), ("b", &[3, 4])], 4; "2x2")]
    #[test_case(&[("a", &[1, 2]), ("b", &[3, 4, 5]), ("c", &[6, 7])], 12; "mixed")]
    #[test]
    fn n_executions_returns_the_correct_count(dimensions: &[(&str, &[usize])], expected: usize) {
        for n_include in 0..3 {
            let m = Executions {
                matrix_dimensions: dims(dimensions),
                compound_dimensions: HashMap::from([(
                    "include".to_string(),
                    vec![HashMap::new(); n_include],
                )]),
                ..Default::default()
            };

            assert_eq!(
                m.n_executions(),
                expected * max(1, n_include),
                "n_include={n_include}"
            );
        }
    }

    #[test]
    fn sorted_dimensions_orders_by_key() {
        let m = Executions {
            matrix_dimensions: dims(&[
                ("z", &[1, 2]),
                ("a", &[3, 4]),
                ("b", &[5, 6]),
                ("C", &[7, 8]),
            ]),
            ..Default::default()
        };

        let sorted_keys: Vec<_> = m
            .sorted_dimensions()
            .iter()
            .map(|(k, _)| k.as_str())
            .collect();

        // we're sorting ascii-betical so uppercase comes first
        assert_eq!(&sorted_keys, &["C", "a", "b", "z"]);
    }

    #[test]
    fn sorted_compound_orders_by_key() {
        let m = Executions {
            compound_dimensions: HashMap::from([
                ("z".to_string(), vec![HashMap::new()]),
                ("a".to_string(), vec![HashMap::new()]),
                ("b".to_string(), vec![HashMap::new()]),
                ("C".to_string(), vec![HashMap::new()]),
            ]),
            ..Default::default()
        };

        let sorted_keys: Vec<_> = m
            .sorted_compound()
            .iter()
            .map(|(k, _)| k.as_str())
            .collect();

        assert_eq!(&sorted_keys, &["C", "a", "b", "z"]);
    }

    #[test_case(
        dims(&[("a", &["X", "Y"]), ("b", &["1", "2"])]),
        HashMap::new(),
        &[
            variable_map(&[("a", "X"), ("b", "1"), ("Z", "Z")]),
            variable_map(&[("a", "X"), ("b", "2"), ("Z", "Z")]),
            variable_map(&[("a", "Y"), ("b", "1"), ("Z", "Z")]),
            variable_map(&[("a", "Y"), ("b", "2"), ("Z", "Z")])
        ];
        "only dimensions"
    )]
    #[test_case(
        HashMap::new(),
        HashMap::from([("include".to_string(), vec![
            variable_map(&[("b", "1"), ("c", "2")]),
            variable_map(&[("b", "3"), ("c", "4")])
        ])]),
        &[
            variable_map(&[("b", "1"), ("c", "2"), ("Z", "Z")]),
            variable_map(&[("b", "3"), ("c", "4"), ("Z", "Z")])
        ];
        "only include"
    )]
    #[test_case(
        dims(&[("a", &["X", "Y"])]),
        HashMap::from([("include".to_string(), vec![
            variable_map(&[("b", "1"), ("c", "2")]),
            variable_map(&[("b", "3"), ("c", "4")])
        ])]),
        &[
            variable_map(&[("a", "X"), ("b", "1"), ("c", "2"), ("Z", "Z")]),
            variable_map(&[("a", "X"), ("b", "3"), ("c", "4"), ("Z", "Z")]),
            variable_map(&[("a", "Y"), ("b", "1"), ("c", "2"), ("Z", "Z")]),
            variable_map(&[("a", "Y"), ("b", "3"), ("c", "4"), ("Z", "Z")]),
        ];
        "dimensions and include"
    )]
    #[test_case(
        HashMap::new(),
        HashMap::new(),
        &[variable_map(&[("Z", "Z")])];
        "no dimensions or include"
    )]
    #[test_case(
        HashMap::new(),
        HashMap::from([
            ("A".to_string(), vec![
                variable_map(&[("a", "1"), ("b", "2")]),
                variable_map(&[("a", "3"), ("b", "4")]),
            ]),
            ("B".to_string(), vec![
                variable_map(&[("c", "5"), ("d", "6")]),
                variable_map(&[("c", "7"), ("d", "8")]),
            ]),
        ]),
        &[
            variable_map(&[("a", "1"), ("b", "2"), ("c", "5"), ("d", "6"), ("Z", "Z")]),
            variable_map(&[("a", "1"), ("b", "2"), ("c", "7"), ("d", "8"), ("Z", "Z")]),
            variable_map(&[("a", "3"), ("b", "4"), ("c", "5"), ("d", "6"), ("Z", "Z")]),
            variable_map(&[("a", "3"), ("b", "4"), ("c", "7"), ("d", "8"), ("Z", "Z")]),
        ];
        "multiple non-conflicting compound groups"
    )]
    #[test]
    fn try_expand_generates_the_expected_variables(
        matrix_dimensions: HashMap<String, Vec<Scalar>>,
        compound_dimensions: HashMap<String, Vec<HashMap<String, Scalar>>>,
        expected: &[HashMap<String, Scalar>],
    ) {
        let m = Executions {
            variables: variable_map(&[("Z", "Z")]),
            matrix_dimensions,
            compound_dimensions,
            ..Default::default()
        };

        let expanded: Vec<_> = m
            .try_expand()
            .unwrap()
            .into_iter()
            .map(|(_, vals)| vals)
            .collect();

        assert_eq!(expanded, expected);
    }

    #[test_case(
        None,
        &["execution_1", "execution_2", "execution_3", "execution_4"];
        "no template"
    )]
    #[test_case(Some("${a}_${b}"), &["X_1", "X_2", "Y_1", "Y_2"]; "valid template")]
    #[test_case(Some("${a}@${b}"), &["X@1", "X@2", "Y@1", "Y@2"]; "template with non-ascii")]
    #[test_case(Some("${a}/${b}"), &["X_1", "X_2", "Y_1", "Y_2"]; "template with forward slash")]
    #[test_case(Some("${a}\\${b}"), &["X_1", "X_2", "Y_1", "Y_2"]; "template with back slash")]
    #[test_case(Some("${a} \t${b}"), &["X__1", "X__2", "Y__1", "Y__2"]; "template with whitespace")]
    #[test_case(Some("${a}_${b}_${c}"), &["X_1_Z", "X_2_Z", "Y_1_Z", "Y_2_Z"]; "valid template using include variable")]
    #[test]
    fn try_expand_generates_the_expected_names(name_template: Option<&str>, expected: &[&str]) {
        let mut m = HashMap::new();
        m.insert("c".to_string(), Scalar::from("Z"));

        let m = Executions {
            name_template: name_template.map(String::from),
            matrix_dimensions: dims(&[("a", &["X", "Y"]), ("b", &["1", "2"])]),
            compound_dimensions: HashMap::from([("include".to_string(), vec![m])]),
            ..Default::default()
        };

        let expanded = m.try_expand().expect("expansion to succeed");
        let names: Vec<_> = expanded.iter().map(|(name, _)| name.as_str()).collect();

        assert_eq!(names, expected);
    }

    #[test_case("${a}-${b}-${c}", &["c"]; "single unknown variable with known")]
    #[test_case("${c}", &["c"]; "single unknown variable")]
    #[test_case("${x}-${c}", &["x", "c"]; "multiple unknown variables")]
    #[test]
    fn try_expand_errors_on_unknown_template_variables(name_template: &str, expected: &[&str]) {
        let m = Executions {
            name_template: Some(name_template.into()),
            matrix_dimensions: dims(&[("a", &["X", "Y"]), ("b", &["1", "2"])]),
            ..Default::default()
        };

        match m.try_expand() {
            Err(Error::UnknownMatrixVariantTemplateVariables { variables }) => {
                assert_eq!(variables, expected)
            }

            Ok(ok) => panic!("expected error, got {ok:?}"),
            Err(e) => panic!("unexpected error: {e}"),
        }
    }

    // Two values would otherwise give duplicate names, hiding the real mistake.
    #[test_case(&["X"]; "one execution")]
    #[test_case(&["X", "Y"]; "several executions")]
    #[test]
    fn try_expand_rejects_double_brace_name_template(values: &[&str]) {
        let m = Executions {
            name_template: Some("run_{{ a }}".into()),
            matrix_dimensions: dims(&[("a", values)]),
            ..Default::default()
        };

        match m.try_expand() {
            Err(Error::DoubleBraceNameTemplate { name_template }) => {
                assert_eq!(name_template, "run_{{ a }}")
            }

            Ok(ok) => panic!("expected error, got {ok:?}"),
            Err(e) => panic!("unexpected error: {e}"),
        }
    }

    #[test]
    fn try_expand_errors_on_duplicate_names() {
        let m = Executions {
            name_template: Some("${a}".into()),
            matrix_dimensions: dims(&[("a", &["X", "Y"]), ("b", &["1", "2"])]),
            ..Default::default()
        };

        match m.try_expand() {
            Err(Error::NonUniqueMatrixVariantNames { duplicates }) => {
                assert_eq!(duplicates, &["X", "Y"])
            }

            Ok(ok) => panic!("expected error, got {ok:?}"),
            Err(e) => panic!("unexpected error: {e}"),
        }
    }

    #[test]
    fn check_dimensions_detects_inconsistent_compound_group() {
        let m = Executions {
            compound_dimensions: HashMap::from([(
                "subjects".to_string(),
                vec![
                    variable_map(&[("foo", "a")]),
                    HashMap::from([("foo".to_string(), Scalar::from(42))]),
                ],
            )]),
            ..Default::default()
        };

        let mut errs = templating::ErrorBuilder::new();
        m.check_dimensions(&mut errs);

        let errs = errs.into_result(()).unwrap_err();
        let error = errs.unwrap_single();
        assert_eq!(
            error.kind,
            templating::ErrorKind::InconsistentMatrixCompound
        );
        assert!(error.message.contains("subjects"));
    }

    #[test]
    fn check_conflicting_keys_detects_conflicts_between_compound_groups() {
        let m = Executions {
            compound_dimensions: HashMap::from([
                ("subjects".to_string(), vec![variable_map(&[("foo", "a")])]),
                ("other".to_string(), vec![variable_map(&[("foo", "b")])]),
            ]),
            ..Default::default()
        };

        let mut errs = templating::ErrorBuilder::new();
        m.check_conflicting_keys(&mut errs);

        let errs = errs.into_result(()).unwrap_err();
        let error = errs.unwrap_single();
        assert_eq!(error.kind, templating::ErrorKind::ConflictingVariables);
        assert_eq!(error.message, "foo");
    }

    #[test_case(&[], "test plan variable"; "from test plan")]
    #[test_case(&["shared"], "CLI variable"; "from cli")]
    #[test]
    fn check_allowed_values_rejects_values_not_in_allowed_values(cli_vars: &[&str], source: &str) {
        let e = executions_with_every_kind_of_variable();
        let variable_sources = cli_vars
            .iter()
            .map(|v| (v.to_string(), StableSource::TestPlan))
            .collect();
        let allowed = HashMap::from([("shared".to_string(), vec![Scalar::from("other")])]);

        let mut errs = templating::ErrorBuilder::new();
        e.check_allowed_values(&variable_sources, &allowed, &mut errs);

        let errs = errs.into_result(()).unwrap_err();
        let error = errs.unwrap_single();
        assert_eq!(error.kind, templating::ErrorKind::ValueNotAllowed);
        assert!(
            error.message.starts_with(&format!("{source} 'shared'")),
            "{}",
            error.message
        );
    }
}
