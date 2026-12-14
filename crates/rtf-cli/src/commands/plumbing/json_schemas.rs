use crate::cli::SchemasConfig;
use rtf_config::formats::{
    EnvironmentConfig, EnvironmentSpec, RawTestPlanConfig, ScenarioConfig, ScenarioSpec,
};
use schemars::generate::SchemaSettings;

pub fn generate_json_schema(config: SchemasConfig) -> anyhow::Result<()> {
    let settings = SchemaSettings::draft07();
    let generator = settings.into_generator();
    let schema = match config {
        SchemasConfig::TestPlan => generator.into_root_schema_for::<RawTestPlanConfig>(),
        SchemasConfig::Environment => {
            generator.into_root_schema_for::<EnvironmentConfig<EnvironmentSpec>>()
        }
        SchemasConfig::Scenario => generator.into_root_schema_for::<ScenarioConfig<ScenarioSpec>>(),
    };
    let val = schema.to_value();
    let json = serde_json::to_string_pretty(&val).expect("JSON Value serialization is infallible");

    println!("{json}");

    Ok(())
}
