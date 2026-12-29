//! Names that decide which remote record a request touches.
//!
//! Each type is created by one `parse` function at the place where text enters
//! the program (the command line or an input file). Later code receives the
//! type, so it cannot swap an endpoint for an ID or forget a check.
//!
//! One kind of name is taken as it is: an endpoint that the service, a
//! snapshot or a managed directory already uses ([`Endpoint::existing`]).
use crate::args::Choice;
use indexmap::IndexSet;
use serde::Serialize;
use std::{fmt, ops::Deref};

/// `.` and `..` would address a different API resource or a parent directory.
pub(crate) fn is_dot_segment(text: &str) -> bool {
    matches!(text, "." | "..")
}

/// Comma-separated values with surrounding whitespace and empty items removed.
/// Repeated items are kept once, in their first position.
pub(crate) fn list(text: &str) -> impl Iterator<Item = &str> {
    text.split(',')
        .map(str::trim)
        .filter(|item| !item.is_empty())
        .collect::<IndexSet<_>>()
        .into_iter()
}

/// The name of an API, e.g. `posts`. One that a person typed is never blank.
#[derive(Clone, Debug, PartialEq, Eq, Hash, PartialOrd, Ord, Serialize)]
#[serde(transparent)]
pub(crate) struct Endpoint(String);

impl Endpoint {
    pub fn parse(text: &str) -> Option<Self> {
        (!text.trim().is_empty()).then(|| Self(text.to_owned()))
    }

    /// A name that the service, a snapshot or a managed directory already
    /// uses. It is not judged here: if no such API exists, the service says so.
    pub fn existing(name: &str) -> Self {
        Self(name.to_owned())
    }

    /// A comma-separated list as accepted by `--endpoints`.
    pub fn list(text: &str) -> Vec<Self> {
        list(text).map(|name| Self(name.to_owned())).collect()
    }

    pub fn as_str(&self) -> &str {
        &self.0
    }
}

/// The ID of one content record. Never blank and never surrounded by
/// whitespace: `" a"` and `"a"` would otherwise name different records in some
/// commands and the same record in others.
#[derive(Clone, Debug, PartialEq, Eq, Hash, PartialOrd, Ord, Serialize)]
#[serde(transparent)]
pub(crate) struct ContentId(String);

impl ContentId {
    pub fn parse(text: &str) -> Option<Self> {
        (!text.is_empty() && text.trim() == text).then(|| Self(text.to_owned()))
    }

    /// A comma-separated list as accepted by `--ids`. Empty items are skipped
    /// and a repeated ID is kept once. `None` if an ID has whitespace around it,
    /// including a space after a comma.
    pub fn list(text: &str) -> Option<Vec<Self>> {
        let mut ids = IndexSet::new();
        for item in text.split(',').filter(|item| !item.trim().is_empty()) {
            ids.insert(Self::parse(item)?);
        }
        Some(ids.into_iter().collect())
    }

    pub fn as_str(&self) -> &str {
        &self.0
    }
}

macro_rules! text {
    ($($name:ident)*) => {$(
        impl Deref for $name {
            type Target = str;
            fn deref(&self) -> &str {
                &self.0
            }
        }
        impl fmt::Display for $name {
            fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
                f.write_str(&self.0)
            }
        }
        impl PartialEq<str> for $name {
            fn eq(&self, other: &str) -> bool {
                self.0 == other
            }
        }
        impl std::borrow::Borrow<str> for $name {
            fn borrow(&self) -> &str {
                &self.0
            }
        }
    )*};
}
text!(Endpoint ContentId);

/// Whether a record is visible through the Content API.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "UPPERCASE")]
pub(crate) enum PublishStatus {
    Draft,
    Publish,
}

impl Choice for PublishStatus {
    const CHOICES: &'static [(&'static str, Self)] =
        &[("DRAFT", Self::Draft), ("PUBLISH", Self::Publish)];
}

impl PublishStatus {
    /// The spelling used in input files: `DRAFT` or `PUBLISH`. The command
    /// line also accepts lower and mixed case.
    pub fn parse(text: &str) -> Option<Self> {
        let found = Self::CHOICES.iter().find(|(name, _)| *name == text);
        found.map(|(_, status)| *status)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn content_ids_reject_surrounding_whitespace_only() {
        for id in ["a", "a b", "a/b", "..", "日本語", "a,b"] {
            assert_eq!(ContentId::parse(id).unwrap().as_str(), id);
        }
        for id in ["", " ", " a", "a ", "\ta", "a\n", "\u{3000}a"] {
            assert!(ContentId::parse(id).is_none(), "{id:?}");
        }
    }

    #[test]
    fn id_lists_skip_empty_items_and_reject_padded_ones() {
        let ids = |text| {
            ContentId::list(text).map(|ids| {
                ids.iter()
                    .map(|id| id.as_str().to_owned())
                    .collect::<Vec<_>>()
            })
        };
        assert_eq!(
            ids("n,,n,item.json"),
            Some(vec!["n".into(), "item.json".into()])
        );
        assert_eq!(ids(" , "), Some(vec![]));
        assert_eq!(ids("a, b"), None);
        assert_eq!(ids(" a"), None);
    }

    #[test]
    fn typed_endpoints_are_never_blank_and_existing_ones_are_kept() {
        assert!(Endpoint::parse(" ").is_none());
        assert_eq!(Endpoint::existing(" ").as_str(), " ");
        assert_eq!(Endpoint::parse(" posts ").unwrap().as_str(), " posts ");
        let names: Vec<_> = Endpoint::list(" a, ,b,a ")
            .iter()
            .map(|e| e.to_string())
            .collect();
        assert_eq!(names, ["a", "b"]);
    }

    #[test]
    fn publish_status_spelling_depends_on_the_source() {
        assert_eq!(PublishStatus::parse("DRAFT"), Some(PublishStatus::Draft));
        assert_eq!(PublishStatus::parse("draft"), None);
        let line = "content status set books 1 --status Publish";
        let (_, command) = crate::args::parse_line(line).unwrap();
        let crate::args::Command::ContentStatusSet(set) = command else {
            panic!("expected content status set")
        };
        assert_eq!(set.status, PublishStatus::Publish);
        assert_eq!(serde_json::json!(PublishStatus::Publish), "PUBLISH");
        assert_eq!(serde_json::json!(PublishStatus::Draft), "DRAFT");
    }
}
