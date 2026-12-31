//! Registry integrity tests: the registry is the heart of the app, so its
//! invariants are enforced here.

use formatshift_core::registry::{count_by_category, find_tool, tools, tools_by_category};
use formatshift_core::types::{Category, OptionSpec, ToolKind};
use std::collections::HashSet;

#[test]
fn exactly_53_tools() {
    assert_eq!(tools().len(), 53, "the spec defines exactly 53 tools");
}

#[test]
fn resizer_rejects_decode_only_formats() {
    // Issue #24: the resizer's output is "same", so it must only accept
    // formats it can encode — HEIC/AVIF decode (via FFmpeg) but have no
    // encoder, and accepting them promised outputs that could never be
    // written. Converting those remains available via heic-to-jpg/png
    // and avif-to-jpg.
    let resizer = find_tool("image-resizer").unwrap();
    for format in resizer.input_formats {
        assert!(
            !matches!(*format, "heic" | "heif" | "avif"),
            "decode-only format {format} accepted by same-output resizer"
        );
    }
    for expected in ["png", "jpg", "jpeg", "webp", "bmp", "tiff"] {
        assert!(
            resizer.input_formats.contains(&expected),
            "resizer lost encodable format {expected}"
        );
    }
}

#[test]
fn unique_ids() {
    let mut seen = HashSet::new();
    for tool in tools() {
        assert!(seen.insert(tool.id), "duplicate tool id: {}", tool.id);
    }
}

#[test]
fn category_counts_match_spec() {
    assert_eq!(count_by_category(Category::Video), 16);
    assert_eq!(count_by_category(Category::Audio), 13);
    assert_eq!(count_by_category(Category::Image), 14);
    assert_eq!(count_by_category(Category::Documents), 5);
    assert_eq!(count_by_category(Category::Editors), 3);
    assert_eq!(count_by_category(Category::Utils), 2);
}

#[test]
fn titles_and_descriptions_present() {
    for tool in tools() {
        assert!(!tool.title.trim().is_empty(), "{}: empty title", tool.id);
        assert!(
            !tool.description.trim().is_empty(),
            "{}: empty description",
            tool.id
        );
        assert!(
            tool.title.len() <= 40,
            "{}: title too long for a card",
            tool.id
        );
    }
}

#[test]
fn formats_documented() {
    for tool in tools() {
        assert!(
            !tool.input_formats.is_empty(),
            "{}: no input formats",
            tool.id
        );
        for fmt in tool.input_formats {
            assert!(
                fmt.chars()
                    .all(|c| c.is_ascii_lowercase() || c.is_ascii_digit()),
                "{}: input format '{}' must be lowercase alphanumeric",
                tool.id,
                fmt
            );
        }
        assert!(
            !tool.output_format.trim().is_empty(),
            "{}: empty output format",
            tool.id
        );
    }
}

#[test]
fn option_ids_unique_per_tool() {
    for tool in tools() {
        let mut seen = HashSet::new();
        for spec in tool.options {
            assert!(
                seen.insert(spec.id()),
                "{}: duplicate option id '{}'",
                tool.id,
                spec.id()
            );
        }
    }
}

#[test]
fn segmented_defaults_are_valid() {
    for tool in tools() {
        for spec in tool.options {
            if let OptionSpec::Segmented {
                choices, default, ..
            } = spec
            {
                assert!(
                    choices.iter().any(|(value, _)| value == default),
                    "{}: segmented default '{}' is not one of the choices",
                    tool.id,
                    default
                );
                for (value, label) in choices.iter() {
                    assert!(!value.is_empty(), "{}: empty choice value", tool.id);
                    assert!(!label.is_empty(), "{}: empty choice label", tool.id);
                }
            }
            if let OptionSpec::AspectRatio {
                ratios,
                modes,
                default_ratio,
                default_mode,
                ..
            } = spec
            {
                assert!(
                    ratios.iter().any(|(value, _)| value == default_ratio),
                    "{}: aspect default '{}' is not one of the ratios",
                    tool.id,
                    default_ratio
                );
                assert!(
                    modes.contains(default_mode),
                    "{}: aspect default mode not in modes",
                    tool.id
                );
                assert!(!modes.is_empty(), "{}: aspect modes empty", tool.id);
            }
            if let OptionSpec::Slider {
                min, max, default, ..
            } = spec
            {
                assert!(min < max, "{}: slider min >= max", tool.id);
                assert!(
                    default >= min && default <= max,
                    "{}: slider default out of range",
                    tool.id
                );
            }
        }
    }
}

#[test]
fn reverse_links_valid_and_symmetric() {
    for tool in tools() {
        if let Some(reverse_id) = tool.reverse {
            let reverse = find_tool(reverse_id)
                .unwrap_or_else(|| panic!("{}: reverse tool '{}' not found", tool.id, reverse_id));
            assert_eq!(
                reverse.reverse,
                Some(tool.id),
                "{}: reverse link to '{}' is not symmetric",
                tool.id,
                reverse_id
            );
            assert_ne!(tool.id, reverse_id, "{}: tool is its own reverse", tool.id);
        }
    }
}

#[test]
fn gif_tools_share_reference_option_set() {
    // The GIF option set is the reference example for the detail panel.
    for id in ["mp4-to-gif", "mov-to-gif", "webm-to-gif"] {
        let tool = find_tool(id).expect("gif tool missing");
        let ids: Vec<&str> = tool.options.iter().map(|o| o.id()).collect();
        assert_eq!(ids, ["width", "fps", "trim"], "{}: unexpected options", id);
        assert_eq!(tool.output_format, "gif");
        assert_eq!(tool.kind, ToolKind::Ffmpeg);
    }
}

#[test]
fn every_category_is_reachable() {
    for category in Category::ALL {
        assert!(
            !tools_by_category(category).is_empty(),
            "category {:?} has no tools",
            category
        );
    }
}

#[test]
fn converters_have_sensible_kinds() {
    for tool in tools() {
        match tool.category {
            Category::Video | Category::Audio => {
                assert_eq!(tool.kind, ToolKind::Ffmpeg, "{}: wrong kind", tool.id)
            }
            Category::Image => {
                assert_eq!(tool.kind, ToolKind::Image, "{}: wrong kind", tool.id)
            }
            Category::Documents => {
                assert_eq!(tool.kind, ToolKind::Document, "{}: wrong kind", tool.id)
            }
            Category::Editors => {
                assert_eq!(tool.kind, ToolKind::Editor, "{}: wrong kind", tool.id)
            }
            Category::Utils => {
                assert!(
                    matches!(tool.kind, ToolKind::Metadata | ToolKind::Frames),
                    "{}: wrong kind",
                    tool.id
                )
            }
        }
    }
}
