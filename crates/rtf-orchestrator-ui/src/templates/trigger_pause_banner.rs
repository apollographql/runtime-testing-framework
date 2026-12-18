use crate::view::TriggerPauseBanner;
use askama::Template;

/// Fragment loaded above every page by htmx on page load. Empty while new test runs are accepted.
#[derive(Debug, Template)]
#[template(path = "trigger_pause_banner.html")]
pub struct TriggerPauseBannerTemplate {
    pub banner: Option<TriggerPauseBanner>,
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::render_fragment;

    #[test]
    fn trigger_pause_banner_snapshot() {
        insta::assert_snapshot!(render_fragment!(TriggerPauseBannerTemplate {
            banner: Some(TriggerPauseBanner {
                text: "New test runs are paused: maintenance (by admin@test.com at 2026-12-18T10:00:00Z)"
                    .to_owned(),
            }),
        }));
    }
}
