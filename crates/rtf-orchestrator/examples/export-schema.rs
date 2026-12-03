//! Write the orchestrator's GraphQL schema SDL to resources/schema.graphql
use rtf_orchestrator::graphql::schema_sdl;
use std::fs;

fn main() {
    fs::write(
        concat!(env!("CARGO_MANIFEST_DIR"), "/resources/schema.graphql"),
        schema_sdl(),
    )
    .expect("failed to write schema SDL");
}
