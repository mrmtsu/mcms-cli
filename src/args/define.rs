use crate::{
    Error, Result,
    values::{ContentId, Endpoint},
};
use clap::{
    Arg, ArgAction, ArgMatches, Command, ValueHint,
    builder::{NonEmptyStringValueParser, PossibleValuesParser},
    value_parser,
};

pub(crate) trait Arguments: Sized {
    const EXAMPLE: Option<&'static str> = None;
    const REQUIRED_GLOBAL: Option<&'static str> = None;

    fn define() -> Vec<Arg>;
    fn parse(m: &Matches) -> Result<Self>;
}

pub(crate) struct NoArguments;

impl Arguments for NoArguments {
    fn define() -> Vec<Arg> {
        vec![]
    }
    fn parse(_: &Matches) -> Result<Self> {
        Ok(Self)
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct Execute(());

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum WriteMode {
    Preview,
    Execute(Execute),
}

pub(crate) trait Choice: Copy + PartialEq + 'static {
    const CHOICES: &'static [(&'static str, Self)];

    fn name(self) -> &'static str {
        let found = Self::CHOICES.iter().find(|(_, value)| *value == self);
        found.expect("every value has a spelling").0
    }
}

#[derive(Clone, Copy)]
pub(crate) struct Range {
    pub id: &'static str,
    pub min: u64,
    pub max: u64,
}

pub(crate) struct Number {
    range: Range,
    text: Option<String>,
}

impl Number {
    pub fn get(&self) -> Result<Option<u64>> {
        let Some(text) = &self.text else {
            return Ok(None);
        };
        let Range { id, min, max } = self.range;
        text.trim()
            .bytes()
            .all(|b| b.is_ascii_digit())
            .then(|| text.trim().parse::<u64>().ok())
            .flatten()
            .filter(|n| (min..=max).contains(n))
            .map(Some)
            .ok_or_else(|| {
                Error::invalid(format!(
                    "Invalid {id}: {text}. Expected integer in range {min}-{max}."
                ))
            })
    }
}

pub(crate) fn flag(id: &'static str, help: &'static str) -> Arg {
    Arg::new(id).long(id).action(ArgAction::SetTrue).help(help)
}

pub(crate) fn required(id: &'static str, help: &'static str) -> Arg {
    Arg::new(id)
        .value_parser(NonEmptyStringValueParser::new())
        .required(true)
        .help(help)
}

pub(crate) fn option(id: &'static str, value: &'static str, help: &'static str) -> Arg {
    required(id, help)
        .long(id)
        .value_name(value)
        .required(false)
}

pub(crate) fn number(range: Range, help: &'static str) -> Arg {
    option(range.id, "N", help).value_parser(value_parser!(u64).range(range.min..=range.max))
}

pub(crate) fn choices<T: Choice>() -> PossibleValuesParser {
    PossibleValuesParser::new(T::CHOICES.iter().map(|(name, _)| *name).collect::<Vec<_>>())
}

pub(crate) fn choice<T: Choice>(id: &'static str, value: &'static str, help: &'static str) -> Arg {
    option(id, value, help).value_parser(choices::<T>())
}

pub(crate) fn file(id: &'static str, help: &'static str) -> Arg {
    option(id, "FILE", help).value_hint(ValueHint::FilePath)
}

pub(crate) fn input() -> Arg {
    file("file", "Read the JSON input from this file").required(true)
}

pub(crate) fn output() -> Arg {
    file("out", "Write the result to this file")
}

pub(crate) fn directory(id: &'static str) -> Arg {
    option(id, "DIR", "Managed content directory")
        .value_hint(ValueHint::DirPath)
        .required(true)
}

pub(crate) fn endpoint() -> Arg {
    required("endpoint", "API endpoint")
}

pub(crate) fn endpoints() -> Arg {
    option(
        "endpoints",
        "LIST",
        "Limit the scope to comma-separated endpoints",
    )
}

pub(crate) fn id() -> Arg {
    required("id", "Content ID")
}

pub(crate) fn ids() -> Arg {
    option("ids", "LIST", "Comma-separated content IDs")
}

pub(crate) fn draft_key() -> Arg {
    option("draft-key", "KEY", "Draft preview key")
}

pub(crate) const PAGE_SIZE: Range = Range {
    id: "limit",
    min: 1,
    max: 100,
};

pub(crate) fn page_size() -> Arg {
    number(PAGE_SIZE, "Results per page (1-100)")
}

pub(crate) const OFFSET: Range = Range {
    id: "offset",
    min: 0,
    max: 100_000,
};

pub(crate) fn offset() -> Arg {
    number(OFFSET, "Number of records to skip (0-100000)")
}

pub(crate) fn strict() -> Arg {
    flag("strict-warnings", "Treat validation warnings as errors")
}

pub(crate) const INTERVAL: Range = Range {
    id: "interval",
    min: 0,
    max: 60_000,
};

pub(crate) fn interval() -> Arg {
    number(INTERVAL, "Delay between writes in milliseconds (0-60000)")
}

pub(crate) fn schema_file() -> Arg {
    file(
        "schema",
        "Use a saved schema bundle instead of fetching schemas",
    )
}

pub(crate) fn snapshot_file() -> Arg {
    file("snapshot", "Read a saved snapshot offline")
}

pub(crate) fn exit_code() -> Arg {
    flag("exit-code", "Exit with status 1 if differences are found")
}

pub(crate) fn category() -> Arg {
    option("category", "CATEGORY", "Filter by documentation category")
        .value_parser(crate::documents::CATEGORIES)
}

pub(crate) struct Matches<'a> {
    command: &'a Command,
    matches: &'a ArgMatches,
    #[cfg(debug_assertions)]
    read: std::cell::RefCell<Vec<&'static str>>,
}

impl<'a> Matches<'a> {
    pub(super) fn new(command: &'a Command, matches: &'a ArgMatches) -> Self {
        Self {
            command,
            matches,
            #[cfg(debug_assertions)]
            read: Default::default(),
        }
    }

    fn mark(&self, _id: &'static str) {
        #[cfg(debug_assertions)]
        self.read.borrow_mut().push(_id);
    }

    pub(super) fn assert_all_read(&self) {
        #[cfg(debug_assertions)]
        for arg in self.command.get_arguments() {
            let id = arg.get_id().as_str();
            assert!(
                arg.is_global_set()
                    || matches!(id, "help" | "version")
                    || self.read.borrow().contains(&id),
                "{} defines {id} but never reads it",
                self.command.get_name()
            );
        }
    }

    fn label(&self, id: &str) -> String {
        self.command
            .get_arguments()
            .find(|arg| arg.get_id() == id)
            .expect("defined argument")
            .to_string()
    }

    pub fn text(&self, id: &'static str) -> Option<String> {
        self.mark(id);
        self.matches
            .try_get_raw(id)
            .expect("defined argument")
            .and_then(|mut values| values.next())
            .map(|value| value.to_str().expect("argv is UTF-8").to_owned())
    }

    pub fn texts(&self, id: &'static str) -> Vec<String> {
        self.mark(id);
        let values = self.matches.try_get_raw(id).expect("defined argument");
        values
            .into_iter()
            .flatten()
            .map(|value| value.to_str().expect("argv is UTF-8").to_owned())
            .collect()
    }

    pub fn required(&self, id: &'static str) -> String {
        self.text(id).expect("required argument")
    }

    pub fn flag(&self, id: &'static str) -> bool {
        self.mark(id);
        *self
            .matches
            .try_get_one::<bool>(id)
            .expect("defined flag")
            .expect("flags default to false")
    }

    pub fn typed<T: Clone + Send + Sync + 'static>(&self, id: &'static str) -> Option<T> {
        self.mark(id);
        self.matches
            .try_get_one::<T>(id)
            .expect("defined argument")
            .cloned()
    }

    pub fn number(&self, range: Range) -> Number {
        Number {
            range,
            text: self.text(range.id),
        }
    }

    pub fn choice<T: Choice>(&self, id: &'static str) -> Option<T> {
        let text = self.text(id)?;
        let found = T::CHOICES
            .iter()
            .find(|(name, _)| name.eq_ignore_ascii_case(&text));
        Some(found.expect("clap limits the choices").1)
    }

    pub fn endpoint(&self) -> Endpoint {
        self.optional_endpoint().expect("required argument")
    }

    pub fn optional_endpoint(&self) -> Option<Endpoint> {
        let text = self.text("endpoint")?;
        Some(Endpoint::parse(&text).expect("blank values are rejected earlier"))
    }

    pub fn endpoints(&self) -> Option<Vec<Endpoint>> {
        self.text("endpoints").map(|names| Endpoint::list(&names))
    }

    pub fn id(&self) -> Result<ContentId> {
        Ok(self.content_id("id")?.expect("required argument"))
    }

    pub fn content_id(&self, id: &'static str) -> Result<Option<ContentId>> {
        let Some(text) = self.text(id) else {
            return Ok(None);
        };
        ContentId::parse(&text).map(Some).ok_or_else(|| {
            Error::invalid(format!(
                "{} must not start or end with whitespace.",
                self.label(id)
            ))
        })
    }

    pub fn content_ids(&self) -> Result<Option<Vec<ContentId>>> {
        self.id_list("ids", ContentId::list)
    }

    pub fn id_list<T>(
        &self,
        id: &'static str,
        list: impl FnOnce(&str) -> Option<Vec<T>>,
    ) -> Result<Option<Vec<T>>> {
        let Some(text) = self.text(id) else {
            return Ok(None);
        };
        list(&text).map(Some).ok_or_else(|| {
            Error::invalid(format!(
                "{} must not contain whitespace around an ID. Separate IDs with commas only.",
                self.label(id)
            ))
        })
    }

    pub fn write_mode(&self) -> WriteMode {
        self.mark("dry-run");
        if self.flag("execute") {
            WriteMode::Execute(Execute(()))
        } else {
            WriteMode::Preview
        }
    }
}
