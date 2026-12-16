//! Every heuristic threshold used by extraction, checks and scoring, named once.
//!
//! A rule that both emits a finding and costs score points must read its
//! threshold from here (usually through a condition method on the metrics or
//! parsed data), so the report and the score can never disagree.

use crate::models::SectionKind;

/// The first lines of the document form its header area, where an ATS expects
/// the contact details (the email must appear there).
pub const HEADER_AREA_LINES: usize = 12;

/// Lines scanned for a phone number. Deliberately wider than the header area, so
/// a number placed below the header is still found.
pub const PHONE_SEARCH_LINES: usize = 40;

/// A whole document with fewer words than this has no usable text.
pub const MIN_USABLE_WORDS: usize = 30;

/// A document with fewer words than this is "very thin" (partial extractability points).
pub const THIN_TEXT_WORDS: usize = 150;

/// A page with fewer words than this is treated as empty.
pub const MIN_WORDS_PER_PAGE: usize = 5;

/// A line with at most this many words counts as a "short" line.
pub const SHORT_LINE_MAX_WORDS: usize = 2;

/// The document-level short-line ratio is only meaningful with at least this many non-empty lines.
pub const MIN_LINES_FOR_SHORT_LINE_RATIO: usize = 10;

/// Short-line ratio above which a layout is flagged as possibly multi-column (no geometry available).
pub const SHORT_LINE_RATIO_ELEVATED: f32 = 0.4;

/// Short-line ratio above which a layout is very likely scrambled (no geometry available).
pub const SHORT_LINE_RATIO_HIGH: f32 = 0.5;

/// When geometry proves a page is a single column, only a ratio above this makes it suspicious.
pub const SHORT_LINE_RATIO_WITH_GEOMETRY: f32 = 0.7;

/// More private-use/unknown glyphs than this is flagged.
pub const MAX_ODD_GLYPHS: usize = 5;

/// A page whose estimated column count reaches this is multi-column.
pub const MIN_COLUMNS_FOR_MULTI_COLUMN: usize = 2;

/// This many upward reading-order jumps (on a page, or across the document) is flagged.
pub const MIN_READING_ORDER_JUMPS: usize = 2;

/// More embedded images than this costs layout points.
pub const MAX_IMAGES_WITHOUT_PENALTY: usize = 3;

/// Up to this many pages is a good resume length.
pub const MAX_GOOD_PAGES: usize = 2;

/// Up to this many pages is long but acceptable; beyond it is too long.
pub const MAX_ACCEPTABLE_PAGES: usize = 3;

/// Sections every resume is expected to have, with the score points each one is worth.
pub const REQUIRED_SECTIONS: &[(SectionKind, u32)] = &[
    (SectionKind::Experience, 6),
    (SectionKind::Education, 4),
    (SectionKind::Skills, 4),
];

/// Optional sections; having at least one of them earns a bonus point.
pub const BONUS_SECTIONS: &[SectionKind] = &[SectionKind::Summary, SectionKind::Projects];
