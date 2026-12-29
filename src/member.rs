//! Members of a service.
use crate::{
    Output, Result,
    args::{Arguments, Matches, required},
    client::Reader,
};
use clap::Arg;

pub(crate) struct Get {
    pub member: String,
}

impl Arguments for Get {
    fn define() -> Vec<Arg> {
        vec![required("member", "Member ID")]
    }

    fn parse(m: &Matches) -> Result<Self> {
        Ok(Self {
            member: m.required("member"),
        })
    }
}

pub(crate) fn get(reader: &Reader, args: &Get) -> Result<Output> {
    reader.get_member(&args.member)
}
