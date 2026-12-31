//! App asset source (issue #20 feedback: real icons in the UI).
//!
//! Serves FormatShift's own SVGs first (vendored Lucide media icons in
//! `assets/icons/` plus the brand mark), then delegates everything else
//! to GPUI Kit's bundled Lucide set — so `svg().path("icons/…")` resolves
//! Kit icons and `svg().path("formatshift/icons/…")` resolves ours.

use gpui_kit::{AssetSource, Result, SharedString};
use std::borrow::Cow;

pub(crate) struct AppAssets;

impl AssetSource for AppAssets {
    fn load(&self, path: &str) -> Result<Option<Cow<'static, [u8]>>> {
        let ours: Option<&'static str> = match path {
            "formatshift/icons/video.svg" => {
                Some(include_str!("../../../../assets/icons/video.svg"))
            }
            "formatshift/icons/image.svg" => {
                Some(include_str!("../../../../assets/icons/image.svg"))
            }
            "formatshift/icons/scissors.svg" => {
                Some(include_str!("../../../../assets/icons/scissors.svg"))
            }
            "formatshift/icons/mark.svg" => Some(include_str!(
                "../../../../docs/app-icon/formatshift-flat-mark.svg"
            )),
            _ => None,
        };
        if let Some(svg) = ours {
            return Ok(Some(Cow::Borrowed(svg.as_bytes())));
        }
        gpui_kit::assets::Assets.load(path)
    }

    fn list(&self, path: &str) -> Result<Vec<SharedString>> {
        gpui_kit::assets::Assets.list(path)
    }
}
