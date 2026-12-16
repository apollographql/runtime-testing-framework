//! Request and response types for `GET /test-plan/{uuid}/details`.
use crate::test_plan::{OrchestratorEnvironment, OrchestratorTestPlan};
use crate::timestamp::GqlTimestamp;
use async_graphql::{Enum, Object, SimpleObject, Union};
use jiff::{Timestamp, ToSpan, civil::Date, tz::TimeZone};
use rtf_config::{
    StableSource, VariableDefinition,
    context::ResolutionContext,
    formats::{self, Executions, ManifestSummary},
    templating::{self, Scalar, Template, TemplateContext},
};
use rtf_core::variables::VariableOverride;
use serde::{Deserialize, Serialize};
use std::{
    collections::{BTreeMap, HashMap, HashSet},
    mem::take,
};
use uuid::Uuid;

pub const DAY_FORMAT: &str = "%Y-%m-%d";
pub const DEFAULT_DAYS_BACK: u32 = 30;
pub const DEFAULT_DAYS: u32 = 30;
pub const MAX_DAYS_BACK: u32 = 365;
pub const MAX_DAYS: u32 = 365;

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct TestPlanDetailsParams {
    #[serde(default = "default_days_back")]
    pub days_back: u32,
    #[serde(default = "default_days")]
    pub days: u32,
    #[serde(default, rename = "ref", skip_serializing_if = "Option::is_none")]
    pub git_ref: Option<String>,
}

fn default_days_back() -> u32 {
    DEFAULT_DAYS_BACK
}

fn default_days() -> u32 {
    DEFAULT_DAYS
}

impl Default for TestPlanDetailsParams {
    fn default() -> Self {
        Self {
            days_back: default_days_back(),
            days: default_days(),
            git_ref: None,
        }
    }
}

impl TestPlanDetailsParams {
    pub fn history_window(&self, now: Timestamp) -> HistoryWindow {
        let days_back = self.days_back.min(MAX_DAYS_BACK);
        let days = self.days.clamp(1, MAX_DAYS);
        let today = utc_date(now);

        let end_of_today = utc_midnight(
            today
                .tomorrow()
                .expect("a date one day after now is representable"),
        );
        let from_date = today
            .checked_sub(i64::from(days_back).days())
            .unwrap_or(today);
        let from = utc_midnight(from_date);
        let raw_to = from_date
            .checked_add(i64::from(days).days())
            .map_or(end_of_today, utc_midnight);

        let to = if raw_to >= utc_midnight(today) {
            end_of_today
        } else {
            raw_to
        };

        HistoryWindow { from, to }
    }
}

/// The UTC calendar date `ts` falls on.
pub fn utc_date(ts: Timestamp) -> Date {
    ts.to_zoned_datetime(TimeZone::UTC).date()
}

/// The instant at the start of `date` in UTC.
pub fn utc_midnight(date: Date) -> Timestamp {
    date.to_zoned_datetime(TimeZone::UTC)
        .expect("midnight UTC on a civil date is a representable timestamp")
        .timestamp()
}

#[derive(Debug, Default, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct HistoryWindow {
    pub from: Timestamp,
    pub to: Timestamp,
}

#[Object]
impl HistoryWindow {
    #[graphql(name = "from")]
    async fn gql_from(&self) -> GqlTimestamp {
        self.from.into()
    }

    #[graphql(name = "to")]
    async fn gql_to(&self) -> GqlTimestamp {
        self.to.into()
    }
}

impl HistoryWindow {
    pub fn days(&self) -> Vec<String> {
        let mut days = Vec::new();
        let mut date = utc_date(self.from);
        let last = utc_date(self.to);

        while date < last {
            days.push(date.strftime(DAY_FORMAT).to_string());
            match date.tomorrow() {
                Ok(next) => date = next,
                Err(_) => break,
            }
        }

        days
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct TestPlanDetails {
    pub uuid: Uuid,
    pub name: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub description: Option<String>,
    pub source: TestPlanSource,
    pub pool: String,
    pub variables: Vec<TestPlanVariable>,
    pub executions: ExecutionsSummary,
    pub environment: Option<EnvironmentSummary>,
    pub history: TestPlanHistory,
    #[serde(default)]
    pub registered_variables: BTreeMap<String, HashMap<String, VariableOverride>>,
    #[serde(default)]
    pub unknown_keys: Vec<String>,
    /// Everything to show the test plan's owners about its config, including each of
    /// `unknown_keys`: see [LoadedTestPlan::warnings](rtf_config::formats::LoadedTestPlan::warnings).
    #[serde(default)]
    pub warnings: Vec<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, SimpleObject)]
pub struct TestPlanSource {
    pub org: String,
    pub repo: String,
    pub path: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub git_ref: Option<String>,
    pub sha: String,
}

#[derive(Debug, Copy, Clone, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
#[derive(Enum)]
pub enum ConfigSection {
    Scenario,
    Environment,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct TestPlanVariable {
    pub name: String,
    pub declarations: Vec<VariableDeclaration>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub current_value: Option<VariableValue>,
    pub required: bool,
}

impl TestPlanVariable {
    pub fn from_test_plan(test_plan: &OrchestratorTestPlan) -> Vec<Self> {
        let include_keys: HashSet<&String> = test_plan.executions.compound_member_names().collect();

        let sections = [
            (
                ConfigSection::Scenario,
                &test_plan.scenario.variable_definitions,
            ),
            (
                ConfigSection::Environment,
                &test_plan.environment.variable_definitions,
            ),
        ];

        let mut by_name: BTreeMap<&String, Vec<VariableDeclaration>> = BTreeMap::new();
        for (section, definitions) in sections {
            for def in definitions
                .iter()
                .filter(|def| !include_keys.contains(&def.name))
            {
                by_name
                    .entry(&def.name)
                    .or_default()
                    .push(VariableDeclaration::new(section, def));
            }
        }

        by_name
            .into_iter()
            .map(|(name, declarations)| {
                let current_value = VariableValue::try_new(test_plan, name);

                TestPlanVariable {
                    name: name.clone(),
                    required: current_value.is_none()
                        && declarations.iter().any(|d| d.default.is_none()),
                    declarations,
                    current_value,
                }
            })
            .collect()
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct VariableDeclaration {
    pub section: ConfigSection,
    pub description: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub default: Option<Scalar>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub allowed_values: Option<Vec<Scalar>>,
}

impl VariableDeclaration {
    fn new(section: ConfigSection, def: &VariableDefinition) -> Self {
        Self {
            section,
            description: def.description.clone(),
            default: def.default.clone(),
            allowed_values: def.allowed_values.clone(),
        }
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum VariableValue {
    Scalar(Scalar),
    Dimension(Vec<Scalar>),
}

impl VariableValue {
    fn try_new(test_plan: &OrchestratorTestPlan, name: &String) -> Option<Self> {
        if let Some(scalar) = test_plan.executions.variables.get(name) {
            return Some(Self::Scalar(scalar.clone()));
        }

        test_plan
            .executions
            .matrix_dimensions
            .get(name)
            .map(|values| Self::Dimension(values.clone()))
    }
}

#[derive(Debug, Default, Clone, PartialEq, Serialize, Deserialize)]
pub struct ExecutionsSummary {
    pub n_executions: usize,
    pub matrix_dimensions: BTreeMap<String, Vec<Scalar>>,
    pub compound_dimensions: BTreeMap<String, Vec<BTreeMap<String, Scalar>>>,
}

impl ExecutionsSummary {
    pub fn new(executions: &Executions) -> Self {
        Self {
            n_executions: executions.n_executions(),
            matrix_dimensions: executions
                .matrix_dimensions
                .iter()
                .map(|(k, v)| (k.clone(), v.clone()))
                .collect(),
            compound_dimensions: executions
                .compound_dimensions
                .iter()
                .map(|(name, entries)| {
                    let entries = entries
                        .iter()
                        .map(|g| g.iter().map(|(k, v)| (k.clone(), v.clone())).collect())
                        .collect();

                    (name.clone(), entries)
                })
                .collect(),
        }
    }
}

#[derive(Debug)]
pub enum EnvironmentSummaryError {
    Formats(formats::Error),
    Templating(templating::Errors),
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum EnvironmentSummary {
    DockerCompose(ManifestEnvironmentSummary),
    K8s(ManifestEnvironmentSummary),
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, SimpleObject)]
pub struct ManifestEnvironmentSummary {
    /// In provider order, which is the order docker compose merges files in.
    pub manifests: Vec<ManifestEntry>,
    pub manifests_vary_by_execution: bool,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub resolved_for_execution: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "status", rename_all = "snake_case")]
#[derive(Union)]
pub enum ManifestEntry {
    Resolved(ManifestLocation),
    Unresolved(UnresolvedManifest),
}

impl ManifestEnvironmentSummary {
    fn new(
        summaries: Vec<ManifestSummary>,
        config_file_url: &str,
        manifests_vary_by_execution: bool,
        resolved_for_execution: Option<String>,
    ) -> Self {
        let manifests = summaries
            .into_iter()
            .map(|summary| match summary {
                ManifestSummary::Resolved {
                    name,
                    url: Some(url),
                } => ManifestEntry::Resolved(ManifestLocation::gh(name, url)),

                ManifestSummary::Resolved { name, url: None } => {
                    ManifestEntry::Resolved(ManifestLocation::inline(name, config_file_url))
                }

                ManifestSummary::Unresolved {
                    name,
                    required_variables,
                } => ManifestEntry::Unresolved(UnresolvedManifest {
                    name,
                    required_variables,
                }),
            })
            .collect();

        Self {
            manifests,
            manifests_vary_by_execution,
            resolved_for_execution,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, SimpleObject)]
pub struct UnresolvedManifest {
    pub name: String,
    pub required_variables: Vec<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize, SimpleObject)]
pub struct ManifestLocation {
    pub name: String,
    pub url: String,
    pub is_inline: bool,
}

impl ManifestLocation {
    pub fn gh(name: impl Into<String>, url: impl Into<String>) -> Self {
        Self {
            name: name.into(),
            url: url.into(),
            is_inline: false,
        }
    }

    pub fn inline(name: impl Into<String>, url: impl Into<String>) -> Self {
        Self {
            name: name.into(),
            url: url.into(),
            is_inline: true,
        }
    }
}

impl EnvironmentSummary {
    /// A summary of what the environment will deploy, resolved for the first execution.
    /// `None` if the environment is skipped entirely (there's nothing to summarise).
    pub async fn try_from_test_plan(
        test_plan: &OrchestratorTestPlan,
        config_file_url: &str,
        ctx: &impl ResolutionContext,
    ) -> Result<Option<Self>, EnvironmentSummaryError> {
        let (execution_name, mut execution) = test_plan
            .try_expand_execution(0)
            .map_err(EnvironmentSummaryError::Formats)?
            .expect("a test plan always expands to at least one execution");

        let variables = take(&mut execution.executions.variables);
        let template_ctx =
            TemplateContext::new(variables, HashMap::new(), ctx.custom_provider_definitions());
        let missing = execution
            .try_template_known(&mut Vec::new(), &StableSource::TestPlan, &template_ctx)
            .map_err(EnvironmentSummaryError::Templating)?;

        // Required variables are only provided at trigger time so we permit them to be missing
        // here, but any other missing variable is an error in the test plan itself.
        let required: HashSet<String> = TestPlanVariable::from_test_plan(test_plan)
            .into_iter()
            .filter_map(|v| v.required.then_some(v.name))
            .collect();

        let mut errs = templating::ErrorBuilder::new();
        for name in missing.into_iter().filter(|name| !required.contains(name)) {
            errs.push(templating::ErrorKind::UnknownVariable, name, &[]);
        }
        errs.into_result(())
            .map_err(EnvironmentSummaryError::Templating)?;

        let summary = |summaries| {
            ManifestEnvironmentSummary::new(
                summaries,
                config_file_url,
                manifests_vary_by_execution(test_plan),
                (test_plan.executions.has_dimensions()).then_some(execution_name),
            )
        };

        match execution.environment.spec {
            OrchestratorEnvironment::K8s(env) => {
                Ok(Some(Self::K8s(summary(env.manifest_summaries(ctx)))))
            }
            OrchestratorEnvironment::DockerCompose(env) => Ok(Some(Self::DockerCompose(summary(
                env.manifest_summaries(ctx),
            )))),
            OrchestratorEnvironment::Null(_) => Ok(None),
        }
    }
}

/// Whether any manifest provider is templated on a dimension variable, which is what would make
/// different executions deploy a different set of manifests.
fn manifests_vary_by_execution(test_plan: &OrchestratorTestPlan) -> bool {
    let dimension_names: HashSet<&String> =
        test_plan.executions.dimension_variable_names().collect();

    test_plan
        .environment
        .spec
        .manifest_template_variables()
        .iter()
        .any(|name| dimension_names.contains(name))
}

#[derive(Debug, Default, Clone, PartialEq, Serialize, Deserialize)]
pub struct TestPlanHistory {
    #[serde(flatten)]
    pub window: HistoryWindow,
    pub runs_by_day: BTreeMap<String, DayCounts>,
    pub execution_durations: DurationHistogram,
}

#[derive(Debug, Default, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, SimpleObject)]
pub struct DayCounts {
    pub successful: u64,
    pub failed: u64,
    pub unrunnable: u64,
}

impl DayCounts {
    pub fn total(&self) -> u64 {
        self.successful + self.failed + self.unrunnable
    }
}

/// Durations are whole seconds, rounded to nearest. An empty histogram has no bins and a `total` of
/// zero, so its bounds are both zero.
#[derive(Debug, Default, Clone, PartialEq, Eq, Serialize, Deserialize, SimpleObject)]
pub struct DurationHistogram {
    pub bins: Vec<DurationBin>,
    pub min_secs: u64,
    pub max_secs: u64,
    pub total: u64,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, SimpleObject)]
pub struct DurationBin {
    pub lower_secs: u64,
    pub upper_secs: u64,
    pub count: u64,
}

#[cfg(test)]
mod tests {
    use super::*;
    use indoc::indoc;
    use rtf_config::context::Context;
    use simple_test_case::test_case;

    fn now() -> Timestamp {
        "2026-08-17T14:32:05Z".parse().unwrap()
    }

    fn day(y: i16, m: i8, d: i8) -> Timestamp {
        utc_midnight(jiff::civil::date(y, m, d))
    }

    /// Exercises every shape the variable summary has to cover: a variable the plan sets, one set as
    /// a matrix dimension, one declared by both sections with differing defaults, one with no default
    /// anywhere, and one supplied by the `include` block.
    const TEST_PLAN: &str = indoc!(
        r#"
        name: my-plan
        description: a test plan
        executions:
          variables:
            message: hello
          matrix_dimensions:
            region:
              - us-east-1
              - eu-west-1
          compound_dimensions:
            include:
              - tier: free
                quota: 10
              - tier: paid
                quota: 100
        scenario:
          name: my-scenario
          description: a scenario
          variable_definitions:
            - name: message
              description: what to say
              default: hi
            - name: shared
              description: used by both sections
              default: from-scenario
            - name: region
              description: where to run
            - name: tier
              description: an include block variable
          docker:
            image: my-image
            command: run
        environment:
          name: my-environment
          description: an environment
          variable_definitions:
            - name: shared
              description: used by both sections
              default: from-environment
            - name: needs_a_value
              description: no default anywhere
              allowed_values:
                - a
                - b
          compose_files:
            - name: compose.yaml
              kind: inline
              content: |
                services:
                  web:
                    image: nginx:1.25
                    deploy:
                      replicas: 2
        "#
    );

    /// A compose file selected by a path templated on a matrix dimension.
    const MATRIX_TEMPLATED_COMPOSE: &str = indoc!(
        r#"
        name: my-plan
        description: a test plan
        executions:
          matrix_dimensions:
            region:
              - us-east-1
              - eu-west-1
        scenario:
          name: my-scenario
          description: a scenario
          docker:
            image: my-image
            command: run
        environment:
          name: my-environment
          description: an environment
          compose_files:
            - name: compose.yaml
              kind: relative_path
              path: "{{ region }}"
        "#
    );

    fn test_plan(yaml: &str) -> OrchestratorTestPlan {
        yaml_serde::from_str(yaml).expect("test plan should deserialize")
    }

    fn variables(yaml: &str) -> Vec<TestPlanVariable> {
        TestPlanVariable::from_test_plan(&test_plan(yaml))
    }

    fn named(vars: &[TestPlanVariable], name: &str) -> TestPlanVariable {
        vars.iter()
            .find(|v| v.name == name)
            .unwrap_or_else(|| panic!("expected a variable named {name} in {vars:?}"))
            .clone()
    }

    fn window_params(days_back: u32, days: u32) -> TestPlanDetailsParams {
        TestPlanDetailsParams {
            days_back,
            days,
            ..Default::default()
        }
    }

    #[test_case(MAX_DAYS_BACK + 1, day(2025, 8, 17); "days_back capped at the maximum")]
    #[test_case(0, day(2026, 8, 17); "zero days back starts today")]
    #[test]
    fn history_window_caps_days_back(days_back: u32, expected_from: Timestamp) {
        let window = window_params(days_back, DEFAULT_DAYS).history_window(now());

        assert_eq!(window.from, expected_from);
    }

    #[test_case(0, 1; "zero days clamped up to one")]
    #[test_case(MAX_DAYS + 1, MAX_DAYS + 1; "days capped at the maximum")]
    #[test]
    fn history_window_clamps_days(days: u32, expected: u32) {
        let window = window_params(MAX_DAYS_BACK, days).history_window(now());

        assert_eq!(window.days().len(), expected as usize);
    }

    #[test_case(DEFAULT_DAYS_BACK, DEFAULT_DAYS, true; "default days_back and days include today")]
    #[test_case(60, 30, false; "before today")]
    #[test]
    fn history_window_includes_all_of_today_when_the_window_intersects_it(
        days_back: u32,
        days: u32,
        included: bool,
    ) {
        let window = window_params(days_back, days).history_window(now());
        let today = day(2026, 8, 17);

        assert_eq!(window.to > today, included, "window: {window:?}");
    }

    #[test]
    fn test_plan_variables_are_ordered_by_name_and_omit_include_block_variables() {
        let names: Vec<_> = variables(TEST_PLAN).into_iter().map(|v| v.name).collect();

        assert_eq!(names, vec!["message", "needs_a_value", "region", "shared"]);
    }

    #[test]
    fn test_plan_variables_report_a_value_the_plan_sets() {
        let message = named(&variables(TEST_PLAN), "message");

        assert_eq!(
            message.current_value,
            Some(VariableValue::Scalar(Scalar::from("hello")))
        );
        assert!(!message.required, "the plan already sets it");
    }

    #[test]
    fn test_plan_variables_report_a_matrix_dimension_as_its_full_value_set() {
        let region = named(&variables(TEST_PLAN), "region");

        assert_eq!(
            region.current_value,
            Some(VariableValue::Dimension(vec![
                Scalar::from("us-east-1"),
                Scalar::from("eu-west-1"),
            ]))
        );
        assert!(!region.required, "the matrix supplies it");
    }

    #[test]
    fn test_plan_variables_record_a_declaration_per_declaring_section() {
        let shared = named(&variables(TEST_PLAN), "shared");
        let defaults: Vec<_> = shared
            .declarations
            .iter()
            .map(|d| (d.section, d.default.clone()))
            .collect();

        assert_eq!(
            defaults,
            vec![
                (ConfigSection::Scenario, Some(Scalar::from("from-scenario"))),
                (
                    ConfigSection::Environment,
                    Some(Scalar::from("from-environment"))
                ),
            ]
        );
        assert!(!shared.required, "both sections have a default");
    }

    #[test]
    fn test_plan_variables_mark_a_variable_with_no_default_as_required() {
        let needs_a_value = named(&variables(TEST_PLAN), "needs_a_value");

        assert!(needs_a_value.required);
        assert_eq!(needs_a_value.current_value, None);
        assert_eq!(
            needs_a_value.declarations[0].allowed_values,
            Some(vec![Scalar::from("a"), Scalar::from("b")])
        );
    }

    #[test]
    fn executions_summary_multiplies_dimensions_by_compound_groups() {
        let summary = ExecutionsSummary::new(&test_plan(TEST_PLAN).executions);

        assert_eq!(
            summary.n_executions, 4,
            "2 regions x 2 compound group entries"
        );
        assert_eq!(summary.matrix_dimensions.len(), 1);
        assert_eq!(summary.compound_dimensions.len(), 1);
        assert_eq!(summary.compound_dimensions["include"].len(), 2);
        assert_eq!(
            summary.compound_dimensions["include"][0].get("tier"),
            Some(&Scalar::from("free"))
        );
    }

    #[test]
    fn executions_summary_reports_multiple_compound_groups_separately() {
        let executions = Executions {
            compound_dimensions: HashMap::from([
                (
                    "subjects".to_string(),
                    vec![
                        HashMap::from([("setup_subject".to_string(), Scalar::from("world!"))]),
                        HashMap::from([("setup_subject".to_string(), Scalar::from("mother"))]),
                    ],
                ),
                (
                    "colours".to_string(),
                    vec![
                        HashMap::from([("foreground".to_string(), Scalar::from("red"))]),
                        HashMap::from([("foreground".to_string(), Scalar::from("black"))]),
                    ],
                ),
            ]),
            ..Default::default()
        };

        let summary = ExecutionsSummary::new(&executions);

        assert_eq!(summary.n_executions, 4, "2 subjects x 2 colours");
        assert_eq!(
            summary.compound_dimensions.keys().collect::<Vec<_>>(),
            vec!["colours", "subjects"],
            "groups are reported separately and ordered by name"
        );
        assert_eq!(summary.compound_dimensions["subjects"].len(), 2);
        assert_eq!(summary.compound_dimensions["colours"].len(), 2);
    }

    const CONFIG_FILE_URL: &str = "https://github.com/org/repo/blob/main/plan.yaml";

    async fn manifest_summary(yaml: &str) -> ManifestEnvironmentSummary {
        let res = EnvironmentSummary::try_from_test_plan(
            &test_plan(yaml),
            CONFIG_FILE_URL,
            &Context::new(),
        )
        .await;

        match res {
            Ok(Some(EnvironmentSummary::DockerCompose(s) | EnvironmentSummary::K8s(s))) => s,
            _ => panic!("expected a manifest summary, got {res:?}"),
        }
    }

    fn inline(name: &str) -> ManifestEntry {
        ManifestEntry::Resolved(ManifestLocation::inline(name, CONFIG_FILE_URL))
    }

    fn unresolved(name: &str, variables: &[&str]) -> ManifestEntry {
        ManifestEntry::Unresolved(UnresolvedManifest {
            name: name.to_string(),
            required_variables: variables.iter().map(|v| v.to_string()).collect(),
        })
    }

    #[tokio::test]
    async fn environment_summary_reports_compose_manifest_locations() {
        let summary = manifest_summary(TEST_PLAN).await;

        assert_eq!(summary.manifests, vec![inline("compose.yaml")]);
        assert!(!summary.manifests_vary_by_execution);
        assert_eq!(
            summary.resolved_for_execution,
            Some("execution_1".to_string())
        );
    }

    #[test]
    fn manifests_vary_by_execution_when_a_compose_path_templates_on_a_dimension() {
        assert!(manifests_vary_by_execution(&test_plan(
            MATRIX_TEMPLATED_COMPOSE
        )));
        assert!(!manifests_vary_by_execution(&test_plan(TEST_PLAN)));
    }

    /// A required variable used outside of the environment manifests.
    const REQUIRED_SCENARIO_VARIABLE: &str = indoc!(
        r#"
        name: my-plan
        description: a test plan
        scenario:
          name: my-scenario
          description: a scenario
          variable_definitions:
            - name: image
              description: no default anywhere
          docker:
            image: "{{ image }}"
            command: run
        environment:
          name: my-environment
          description: an environment
          compose_files:
            - name: compose.yaml
              kind: inline
              content: "services: {}"
        "#
    );

    #[tokio::test]
    async fn environment_summary_tolerates_a_required_variable_outside_the_manifests() {
        let summary = manifest_summary(REQUIRED_SCENARIO_VARIABLE).await;

        assert_eq!(summary.manifests, vec![inline("compose.yaml")]);
    }

    const REQUIRED_COMPOSE_PATH: &str = indoc!(
        r#"
        name: my-plan
        description: a test plan
        scenario:
          name: my-scenario
          description: a scenario
          docker:
            image: my-image
            command: run
        environment:
          name: my-environment
          description: an environment
          variable_definitions:
            - name: overlay
              description: no default anywhere
          compose_files:
            - name: base.yaml
              kind: inline
              content: "services: {}"
            - name: overlay.yaml
              kind: relative_path
              path: "{{ overlay }}"
            - name: final.yaml
              kind: inline
              content: "services: {}"
        "#
    );

    #[tokio::test]
    async fn environment_summary_reports_compose_files_set_by_a_required_variable_in_merge_order() {
        let summary = manifest_summary(REQUIRED_COMPOSE_PATH).await;

        assert_eq!(
            summary.manifests,
            vec![
                inline("base.yaml"),
                unresolved("overlay.yaml", &["overlay"]),
                inline("final.yaml"),
            ]
        );
    }

    const REQUIRED_K8S_PATH: &str = indoc!(
        r#"
        name: my-k8s-plan
        description: a k8s test plan
        scenario:
          name: my-scenario
          description: a scenario
          docker:
            image: my-image
            command: run
        environment:
          name: my-environment
          description: an environment
          variable_definitions:
            - name: manifest_path
              description: no default anywhere
          resources:
            - name: deployment.yaml
              kind: github_file
              org: some-org
              repo: some-repo
              path: "{{ manifest_path }}"
            - name: service.yaml
              kind: github_file
              org: some-org
              repo: some-repo
              path: k8s/service.yaml
        "#
    );

    #[tokio::test]
    async fn environment_summary_reports_k8s_manifests_set_by_a_required_variable() {
        let summary = manifest_summary(REQUIRED_K8S_PATH).await;

        assert_eq!(
            summary.manifests,
            vec![
                unresolved("deployment.yaml", &["manifest_path"]),
                ManifestEntry::Resolved(ManifestLocation::gh(
                    "service.yaml",
                    "https://github.com/some-org/some-repo/blob/HEAD/k8s/service.yaml"
                )),
            ]
        );
    }

    #[tokio::test]
    async fn environment_summary_errors_on_an_undeclared_variable() {
        let yaml = REQUIRED_SCENARIO_VARIABLE.replace("\"{{ image }}\"", "\"{{ typo }}\"");

        let res = EnvironmentSummary::try_from_test_plan(
            &test_plan(&yaml),
            CONFIG_FILE_URL,
            &Context::new(),
        )
        .await;

        match res {
            Err(EnvironmentSummaryError::Templating(errs)) => {
                let kinds: Vec<_> = errs.iter().map(|e| (e.kind, e.message.as_str())).collect();
                assert_eq!(
                    kinds,
                    vec![(templating::ErrorKind::UnknownVariable, "typo")]
                );
            }
            _ => panic!("expected a templating error, got {res:?}"),
        }
    }

    const K8S_TEST_PLAN: &str = indoc!(
        r#"
        name: my-k8s-plan
        description: a k8s test plan
        scenario:
          name: my-scenario
          description: a scenario
          docker:
            image: my-image
            command: run
        environment:
          name: my-environment
          description: an environment
          resources:
            - name: deployment.yaml
              kind: github_file
              org: some-org
              repo: some-other-repo
              path: k8s/deployment.yaml
              git_ref: a-branch
            - name: service.yaml
              kind: github_file
              org: some-org
              repo: some-other-repo
              path: k8s/service.yaml
            - name: kustomization.yaml
              kind: inline
              content: |
                resources:
                  - deployment.yaml
                  - service.yaml
        "#
    );

    #[tokio::test]
    async fn environment_summary_reports_k8s_manifest_locations_unpinned() {
        let res = EnvironmentSummary::try_from_test_plan(
            &test_plan(K8S_TEST_PLAN),
            "https://github.com/some-org/some-repo/blob/main/test-plans/my-k8s-plan.yaml",
            &Context::new(),
        )
        .await;

        let summary = match res {
            Ok(Some(EnvironmentSummary::K8s(summary))) => summary,
            _ => panic!("expected a k8s summary, got {res:?}"),
        };

        assert_eq!(
            summary.manifests,
            vec![
                ManifestEntry::Resolved(ManifestLocation::gh(
                    "deployment.yaml",
                    "https://github.com/some-org/some-other-repo/blob/a-branch/k8s/deployment.yaml"
                )),
                ManifestEntry::Resolved(ManifestLocation::gh(
                    "service.yaml",
                    "https://github.com/some-org/some-other-repo/blob/HEAD/k8s/service.yaml"
                )),
                ManifestEntry::Resolved(ManifestLocation::inline(
                    "kustomization.yaml",
                    "https://github.com/some-org/some-repo/blob/main/test-plans/my-k8s-plan.yaml"
                )),
            ]
        );
        assert_eq!(summary.resolved_for_execution, None);
    }
}
