//! The "Effective Skill Points" header added to skill list screenshots.
//!
//! Works on the finished image only: finds the uma details dialog's tab bar
//! with the Skills tab selected, and inserts a header row between the tabs and
//! the skill list: "Skills" on the left, "Effective Skill Points: 4,260" on the
//! right.

use ab_glyph::{point, Font, FontRef, PxScale, ScaleFont};

use crate::stitch::Frame;

/// Rounded M+ 1c ExtraBold, Latin subset (SIL Open Font License, see assets/).
static FONT: &[u8] = include_bytes!("../assets/mplus-rounded-800.ttf");

const TEXT: [u8; 3] = [107, 63, 30];
const RULE: [u8; 3] = [222, 214, 204];

/// Where the selected Skills tab sits.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct TabBar {
    pub top: usize,
    /// First row below the tab bar.
    pub bottom: usize,
    /// Left edge of the Skills tab, and right edge of the whole bar (three equal tabs).
    pub left: usize,
    pub right: usize,
}

/// The saturated green of a selected tab (blurred scenery behind the dialog
/// is paler, with much more blue).
fn is_green(p: &[u8]) -> bool {
    let (r, g, b) = (p[0] as i32, p[1] as i32, p[2] as i32);
    g > r + 40 && g > 150 && b < 70
}

fn is_light(p: &[u8]) -> bool {
    p[0] > 170 && p[1] > 170 && p[2] > 170
}

/// Row `y` crosses a selected first tab: a green run followed by at least
/// twice its width of light (unselected) tabs.
fn tab_row(frame: &Frame, y: usize) -> Option<(usize, usize)> {
    let row = frame.row(y);
    let w = frame.width;
    let min_run = (w / 30).max(40);
    let mut x = 0;
    while x < w {
        if !is_green(&row[x * 4..x * 4 + 4]) {
            x += 1;
            continue;
        }
        // The tab's label (white text) breaks the green up; bridge short gaps.
        let start = x;
        let gap = (w / 80).max(16);
        let mut end = x;
        while x < w && x - end <= gap {
            if is_green(&row[x * 4..x * 4 + 4]) {
                end = x + 1;
            }
            x += 1;
        }
        x = end;
        let len = x - start;
        if len < min_run || start + 3 * len > w + len / 8 {
            continue;
        }
        // The two other tabs, skipping the border right after the green part.
        let from = x + len / 16;
        let to = (start + 3 * len).min(w);
        let span = &row[from * 4..to * 4];
        let light = span.chunks_exact(4).filter(|p| is_light(p)).count();
        let green = span.chunks_exact(4).filter(|p| is_green(p)).count();
        if light * 2 >= to - from && green * 20 <= to - from {
            return Some((start, start + 3 * len));
        }
    }
    None
}

/// Find the uma details tab bar with Skills selected, if the image shows one.
pub fn find_skills_tab(frame: &Frame) -> Option<TabBar> {
    let min_rows = (frame.height / 80).max(10);
    let mut y = 0;
    while y < frame.height {
        let Some((left, right)) = tab_row(frame, y) else {
            y += 1;
            continue;
        };
        let top = y;
        let mut l = left;
        let mut r = right;
        // Rounded corners make the first and last rows a little narrower.
        let tol = ((right - left) / 15).max(6);
        while y < frame.height {
            match tab_row(frame, y) {
                Some((a, b)) if a.abs_diff(left) <= tol && b.abs_diff(right) <= tol => {
                    l = l.min(a);
                    r = r.max(b);
                    y += 1;
                }
                _ => break,
            }
        }
        let bar = TabBar { top, bottom: y, left: l, right: r.min(frame.width) };
        // Tabs sit on the dialog's plain background (the stats header, also
        // green and white, has the stats right under it).
        if y - top >= min_rows && insert_row(frame, &bar).is_some() {
            return Some(bar);
        }
    }
    None
}

/// Row to insert the header at: the middle of the plain gap under the tab bar.
fn insert_row(frame: &Frame, bar: &TabBar) -> Option<usize> {
    let plain = |y: usize| {
        let row = &frame.row(y)[bar.left * 4..bar.right * 4];
        let first = &row[..4];
        row.chunks_exact(4).all(|p| (0..3).all(|c| p[c].abs_diff(first[c]) <= 6)) && is_light(first)
    };
    let limit = (bar.bottom + (bar.bottom - bar.top) / 2).min(frame.height);
    let start = (bar.bottom..limit).find(|&y| plain(y))?;
    let end = (start..limit).find(|&y| !plain(y)).unwrap_or(limit);
    Some((start + end) / 2)
}

/// Insert the header under the Skills tab. `None` if the image doesn't show
/// the Skills tab of the uma details dialog.
pub fn add_sp_header(frame: &Frame, sp_text: &str) -> Option<Frame> {
    let bar = find_skills_tab(frame)?;
    let at = insert_row(frame, &bar)?;
    let bar_h = bar.bottom - bar.top;
    let band_h = bar_h * 11 / 10;
    let w = frame.width;
    let stride = w * 4;

    // The plain row at `at`, repeated, so the dialog's edges carry on through the band.
    let mut band = Vec::with_capacity(band_h * stride);
    for _ in 0..band_h {
        band.extend_from_slice(frame.row(at));
    }
    let mut band = Frame::new(w, band_h, band);

    let font = FontRef::try_from_slice(FONT).ok()?;
    let px = band_h as f32 * 0.66;
    let pad = (bar_h / 3).max(4);
    let left_x = bar.left + pad;
    let right_x = bar.right.saturating_sub(pad);
    let label = "Skills";
    let value = format!("Effective Skill Points: {sp_text}");
    let label_w = text_width(&font, px, label);
    let value_w = text_width(&font, px, &value);
    let baseline = (band_h as f32 + px * 0.62) / 2.0;
    draw_text(&mut band, &font, px, left_x as f32, baseline, label, TEXT);
    let value_x = right_x as f32 - value_w;
    draw_text(&mut band, &font, px, value_x, baseline, &value, TEXT);
    // Thin rule between the two, like a section heading.
    let gap = px * 0.5;
    let (r0, r1) = ((left_x as f32 + label_w + gap) as usize, (value_x - gap).max(0.0) as usize);
    let ry = (baseline - px * 0.3) as usize;
    if r1 > r0 + 10 && ry < band_h {
        for x in r0..r1.min(w) {
            band.rgba[(ry * w + x) * 4..(ry * w + x) * 4 + 3].copy_from_slice(&RULE);
        }
    }

    let mut out = Vec::with_capacity(frame.rgba.len() + band.rgba.len());
    out.extend_from_slice(&frame.rgba[..at * stride]);
    out.extend_from_slice(&band.rgba);
    out.extend_from_slice(&frame.rgba[at * stride..]);
    Some(Frame::new(w, frame.height + band_h, out))
}

fn text_width(font: &FontRef, px: f32, text: &str) -> f32 {
    let f = font.as_scaled(PxScale::from(px));
    let mut x = 0.0;
    let mut prev = None;
    for c in text.chars() {
        let id = f.glyph_id(c);
        if let Some(p) = prev {
            x += f.kern(p, id);
        }
        x += f.h_advance(id);
        prev = Some(id);
    }
    x
}

fn draw_text(img: &mut Frame, font: &FontRef, px: f32, x0: f32, baseline: f32, text: &str, color: [u8; 3]) {
    let f = font.as_scaled(PxScale::from(px));
    let mut x = x0;
    let mut prev = None;
    for c in text.chars() {
        let id = f.glyph_id(c);
        if let Some(p) = prev {
            x += f.kern(p, id);
        }
        let glyph = id.with_scale_and_position(PxScale::from(px), point(x, baseline));
        x += f.h_advance(id);
        prev = Some(id);
        let Some(outline) = font.outline_glyph(glyph) else { continue };
        let b = outline.px_bounds();
        outline.draw(|gx, gy, cov| {
            let (px_x, px_y) = (b.min.x as i32 + gx as i32, b.min.y as i32 + gy as i32);
            if px_x < 0 || px_y < 0 || px_x as usize >= img.width || px_y as usize >= img.height {
                return;
            }
            let i = (px_y as usize * img.width + px_x as usize) * 4;
            let a = cov.clamp(0.0, 1.0);
            for ch in 0..3 {
                let bg = img.rgba[i + ch] as f32;
                img.rgba[i + ch] = (bg + (color[ch] as f32 - bg) * a).round() as u8;
            }
        });
    }
}
