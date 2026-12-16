use crate::models::PageLayout;
use crate::thresholds::MIN_READING_ORDER_JUMPS;

/// Axis-aligned bounding box of an extracted text segment in PDF points
/// (origin at bottom-left, so `top >= bottom` and `right >= left`).
#[derive(Debug, Clone)]
pub struct TextBox {
    pub left: f32,
    pub right: f32,
    pub bottom: f32,
    pub top: f32,
    pub text: String,
}

impl TextBox {
    fn height(&self) -> f32 {
        (self.top - self.bottom).abs()
    }
}

/// Analyze geometric bounding boxes from a single PDF page to detect:
/// - True multi-column layouts (vertical gutters separating side-by-side text columns)
/// - Reading-order jumps (extracted text jumping back up the page across columns/text boxes)
/// - Suspiciously tiny text segments (< 5pt height)
pub fn analyze_page_layout(boxes: &[TextBox]) -> PageLayout {
    let items: Vec<&TextBox> = boxes
        .iter()
        .filter(|b| !b.text.trim().is_empty() && (b.right - b.left) > 0.5 && b.height() > 0.5)
        .collect();

    if items.is_empty() {
        return PageLayout {
            estimated_columns: 0,
            reading_order_jumps: 0,
            tiny_text_segments: 0,
        };
    }

    // 1. Tiny text segments (< 5pt height with at least 2 non-space chars)
    let tiny_text_segments = items
        .iter()
        .filter(|b| b.height() < 5.0 && b.text.trim().chars().count() >= 2)
        .count();

    // 2. Reading-order upward jumps in extracted order.
    // Ignore minor baseline tweaks (< 18pt, roughly 1.5 normal lines).
    let mut reading_order_jumps = 0usize;
    for pair in items.windows(2) {
        let prev = pair[0];
        let curr = pair[1];
        if curr.top > prev.top + 18.0 {
            reading_order_jumps += 1;
        }
    }

    // 3. Group boxes into horizontal rows by vertical overlap.
    // Sort a copy top-to-bottom (descending `top`), then left-to-right.
    let mut sorted: Vec<&TextBox> = items.clone();
    sorted.sort_by(|a, b| {
        b.top
            .total_cmp(&a.top)
            .then_with(|| a.left.total_cmp(&b.left))
    });

    let mut rows: Vec<Vec<&TextBox>> = Vec::new();
    for b in sorted {
        let placed = rows.iter_mut().rev().take(6).find(|row| {
            let ref_top = row.iter().map(|r| r.top).fold(f32::NEG_INFINITY, f32::max);
            let ref_bot = row.iter().map(|r| r.bottom).fold(f32::INFINITY, f32::min);
            let overlap = ref_top.min(b.top) - ref_bot.max(b.bottom);
            let min_h = (ref_top - ref_bot).min(b.height()).max(1.0);
            overlap >= 0.4 * min_h
        });
        match placed {
            Some(row) => row.push(b),
            None => rows.push(vec![b]),
        }
    }

    for row in &mut rows {
        row.sort_by(|a, b| a.left.total_cmp(&b.left));
    }

    // Find candidate vertical gutter midpoints across rows where two substantial
    // segments sit side-by-side separated by >= 24pt.
    // Bucket split x-coordinates in 20pt bins so a consistent column gutter accumulates votes.
    let mut gutter_rows: std::collections::BTreeMap<i32, usize> = std::collections::BTreeMap::new();
    let mut split_row_count = 0usize;

    for row in &rows {
        let mut row_bins: std::collections::BTreeSet<i32> = std::collections::BTreeSet::new();
        for pair in row.windows(2) {
            let left = pair[0];
            let right = pair[1];
            let gap = right.left - left.right;
            let left_chars = left.text.trim().chars().count();
            let right_chars = right.text.trim().chars().count();
            if gap >= 24.0 && left_chars >= 3 && right_chars >= 3 {
                let midpoint = (left.right + right.left) / 2.0;
                let bin = (midpoint / 25.0).round() as i32;
                row_bins.insert(bin);
            }
        }
        if !row_bins.is_empty() {
            split_row_count += 1;
            for bin in row_bins {
                *gutter_rows.entry(bin).or_insert(0) += 1;
            }
        }
    }

    let total_rows = rows.len().max(1);
    let max_gutter_votes = gutter_rows.values().copied().max().unwrap_or(0);
    let split_ratio = split_row_count as f32 / total_rows as f32;

    // A true multi-column layout has either:
    // - A consistent gutter across >= 4 rows AND >= 25% of all rows (or >= 6 rows), OR
    // - Multiple side-by-side rows (>= 3) combined with upward reading-order jumps
    //   (>= MIN_READING_ORDER_JUMPS).
    // This avoids false positives from 2-3 right-aligned dates on a single-column resume.
    let is_multi_col = (max_gutter_votes >= 4 && split_ratio >= 0.25)
        || max_gutter_votes >= 6
        || (split_row_count >= 3 && reading_order_jumps >= MIN_READING_ORDER_JUMPS);

    let estimated_columns = if is_multi_col {
        // Count well-supported distinct gutters (separated by at least 2 bins) to distinguish 2 vs 3 columns.
        let strong_bins: Vec<i32> = gutter_rows
            .into_iter()
            .filter(|(_, count)| *count >= 4)
            .map(|(bin, _)| bin)
            .collect();
        let mut distinct_gutters = 0usize;
        let mut last_bin: Option<i32> = None;
        for bin in strong_bins {
            if last_bin.is_none_or(|prev| (bin - prev).abs() >= 3) {
                distinct_gutters += 1;
                last_bin = Some(bin);
            }
        }
        (distinct_gutters + 1).max(2)
    } else {
        1
    };

    PageLayout {
        estimated_columns,
        reading_order_jumps,
        tiny_text_segments,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn tbox(left: f32, right: f32, bottom: f32, top: f32, text: &str) -> TextBox {
        TextBox {
            left,
            right,
            bottom,
            top,
            text: text.to_string(),
        }
    }

    #[test]
    fn single_column_resume_with_right_aligned_dates_is_one_column() {
        let mut boxes = Vec::new();
        for i in 0..20 {
            let y = 760.0 - (i as f32) * 20.0;
            boxes.push(tbox(
                50.0,
                320.0,
                y - 10.0,
                y,
                "Led migration of backend services",
            ));
            if i == 3 || i == 10 {
                // Occasional right-aligned date on job title rows
                boxes.push(tbox(450.0, 550.0, y - 10.0, y, "2020 - Present"));
            }
        }
        let layout = analyze_page_layout(&boxes);
        assert_eq!(layout.estimated_columns, 1);
        assert_eq!(layout.reading_order_jumps, 0);
        assert_eq!(layout.tiny_text_segments, 0);
    }

    #[test]
    fn true_two_column_layout_is_detected() {
        let mut boxes = Vec::new();
        // Left column (x: 40..190), then right column (x: 240..540)
        for i in 0..8 {
            let y = 740.0 - (i as f32) * 20.0;
            boxes.push(tbox(40.0, 190.0, y - 10.0, y, "Sidebar skill item"));
        }
        for i in 0..8 {
            let y = 740.0 - (i as f32) * 20.0;
            boxes.push(tbox(
                240.0,
                540.0,
                y - 10.0,
                y,
                "Main column experience bullet",
            ));
        }
        let layout = analyze_page_layout(&boxes);
        assert_eq!(layout.estimated_columns, 2);
        assert!(layout.reading_order_jumps >= 1);
    }

    #[test]
    fn tiny_text_segments_are_counted() {
        let boxes = vec![
            tbox(50.0, 200.0, 700.0, 712.0, "Normal heading"),
            tbox(50.0, 200.0, 690.0, 693.0, "hidden keywords here"),
        ];
        let layout = analyze_page_layout(&boxes);
        assert_eq!(layout.tiny_text_segments, 1);
    }
}
