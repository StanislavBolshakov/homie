//! The pages of the web interface as the binary carries them: built from
//! `ui/` into three files of fixed names, each read with the page.

/// The page.
pub const INDEX: &[u8] = include_bytes!("../../ui/dist/index.html");
/// The code of the pages.
pub const SCRIPT: &[u8] = include_bytes!("../../ui/dist/app.js");
/// The style of the pages.
pub const STYLE: &[u8] = include_bytes!("../../ui/dist/app.css");
