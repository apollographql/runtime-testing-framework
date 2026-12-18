//! GraphQL API for the client facing functionality of the orchestrator.
use crate::db::{TestExecution, TestRun};
use async_graphql::{EmptySubscription, SDLExportOptions, dataloader::DataLoader};
use tokio::spawn;

mod cluster_summary;
mod event_queue;
mod guards;
mod loaders;
mod mutation_root;
mod query_root;
mod test_execution;
mod test_plan;
mod test_plan_details;
mod test_run;
mod trigger_acceptance;
mod user;

use loaders::{ById, Status, StatusAll};
use mutation_root::MutationRoot;
use query_root::QueryRoot;
use test_run::{RunExecutions, TriggerVariables};

pub type Schema = async_graphql::Schema<QueryRoot, MutationRoot, EmptySubscription>;

pub fn build_schema() -> Schema {
    Schema::build(QueryRoot, MutationRoot, EmptySubscription)
        .data(DataLoader::new(ById::<TestRun>::new(), spawn))
        .data(DataLoader::new(Status::<TestRun>::new(), spawn))
        .data(DataLoader::new(StatusAll::<TestRun>::new(), spawn))
        .data(DataLoader::new(TriggerVariables, spawn))
        .data(DataLoader::new(RunExecutions, spawn))
        .data(DataLoader::new(Status::<TestExecution>::new(), spawn))
        .data(DataLoader::new(StatusAll::<TestExecution>::new(), spawn))
        .finish()
}

pub fn schema_sdl() -> String {
    build_schema().sdl_with_options(
        SDLExportOptions::new()
            .sorted_fields()
            .sorted_arguments()
            .sorted_enum_items()
            .use_space_ident()
            .indent_width(2),
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn checked_in_schema_is_up_to_date() {
        assert!(
            schema_sdl() == include_str!("../../resources/schema.graphql"),
            "resources/schema.graphql is out of date: regenerate it using `cargo run -p rtf-orchestrator --example export-schema`"
        );
    }
}
