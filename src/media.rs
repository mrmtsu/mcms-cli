//! Listing, uploading and deleting media files. Finding unused media is
//! part of the content analysis.
use crate::{
    Error, Output, Result, Written,
    args::{
        Arguments, Matches, Number, PAGE_SIZE, WriteMode, WriteOperation, flag, option, page_size,
        required,
    },
    client::{PreviewOrWrite, Reader},
};
use clap::{Arg, ValueHint};
use reqwest::Url;
use serde_json::json;

pub(crate) struct List {
    pub limit: Number,
    pub image_only: bool,
    pub file_name: Option<String>,
    pub token: Option<String>,
}

impl Arguments for List {
    fn define() -> Vec<Arg> {
        vec![
            page_size(),
            flag("image-only", "Return images only"),
            option("file-name", "NAME", "Filter by file name"),
            option("token", "TOKEN", "Next page token"),
        ]
    }

    fn parse(m: &Matches) -> Result<Self> {
        Ok(Self {
            limit: m.number(PAGE_SIZE),
            image_only: m.flag("image-only"),
            file_name: m.text("file-name"),
            token: m.text("token"),
        })
    }
}

pub(crate) fn list(reader: &Reader, args: &List) -> Result<Output> {
    reader.list_media(
        &json!({"limit":args.limit.get()?,"imageOnly":args.image_only.then_some(true),"fileName":args.file_name,"token":args.token}),
    )
}

pub(crate) struct Upload {
    pub mode: WriteMode,
    pub path: String,
}

impl Arguments for Upload {
    fn define() -> Vec<Arg> {
        vec![required("path", "Local file").value_hint(ValueHint::FilePath)]
    }

    fn parse(m: &Matches) -> Result<Self> {
        Ok(Self {
            mode: m.write_mode(),
            path: m.required("path"),
        })
    }
}

pub(crate) fn upload(access: &PreviewOrWrite, args: &Upload) -> Result<Written> {
    let p = &args.path;
    if let Some(writer) = access.writer() {
        return writer.upload_media(p).map(Written::Done);
    }
    let file = std::fs::metadata(p).map_err(|_| {
        Error::invalid(format!("Could not read file: {p}")).details(json!({"path":p}))
    })?;
    if !file.is_file() {
        return Err(Error::invalid(format!("Path is not a file: {p}")).details(json!({"path":p})));
    }
    let operation = WriteOperation::MediaUpload;
    Ok(Written::Preview(Output::new(operation.describe(
        json!({"dryRun":true,"operation":operation.name(),"path":p,"size":file.len()}),
    ))))
}

pub(crate) struct Delete {
    pub mode: WriteMode,
    pub url: String,
}

impl Arguments for Delete {
    fn define() -> Vec<Arg> {
        vec![
            option("url", "URL", "Media URL")
                .required(true)
                .value_hint(ValueHint::Url),
        ]
    }

    fn parse(m: &Matches) -> Result<Self> {
        Ok(Self {
            mode: m.write_mode(),
            url: m.required("url"),
        })
    }
}

pub(crate) fn delete(access: &PreviewOrWrite, args: &Delete) -> Result<Written> {
    let raw = &args.url;
    let url = Url::parse(raw)
        .ok()
        .filter(|u| matches!(u.scheme(), "http" | "https"))
        .ok_or_else(|| {
            Error::invalid(format!("Invalid url: {raw}. Expected a valid http(s) URL."))
        })?
        .to_string();
    if let Some(writer) = access.writer() {
        return writer.delete_media(&url).map(Written::Done);
    }
    let operation = WriteOperation::MediaDelete;
    Ok(Written::Preview(Output::new(operation.describe(
        json!({"dryRun":true,"operation":operation.name(),"url":url}),
    ))))
}
