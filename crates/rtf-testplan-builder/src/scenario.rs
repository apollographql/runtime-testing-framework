//! The default `scenario.yaml`: an alpine container that requests the nginx welcome page.
use rtf_config::{
    formats::{DockerCommand, DockerScenario, OutputCollection, ScenarioConfig, ScenarioExecution},
    templating::Field,
};
use std::collections::HashMap;

const COMMAND: &str = "wget -qO- http://hello-world:80";

pub(crate) fn new_scenario(name: &str) -> ScenarioConfig<ScenarioExecution> {
    ScenarioConfig {
        name: format!("{name}-scenario"),
        description: "Requests the nginx welcome page and fails if the request fails".to_string(),
        variable_definitions: Vec::new(),
        custom_providers: Vec::new(),
        execution: ScenarioExecution::Docker(DockerScenario {
            docker: DockerCommand {
                image: Field::Resolved("alpine".to_string()),
                tag: Some(Field::Resolved("latest".to_string())),
                command: Field::Resolved(COMMAND.to_string()),
            },
            env_vars: HashMap::new(),
            file_providers: Vec::new(),
            output_collection: OutputCollection::default(),
        }),
    }
}
