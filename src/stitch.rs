//! Platform-independent frame collection and stitching.
//!
//! Frames arrive as RGBA8 images of identical size. The collector finds the
//! rectangle of the screen that scrolls (for example a skill list inside a
//! dialog), keeps only frames that are far enough apart to be useful, then
//! lines them up and composites them into one tall image cropped around that
//! rectangle. Everything outside the rectangle (blurred menus, background) is
//! ignored when matching, so it can't pull the alignment off.

/// Size of the change-detection grid cells, in pixels.
const CELL: usize = 8;
/// A grid cell counts as changed when its mean luma moves this much from the first frame.
const CELL_THRESHOLD: f32 = 8.0;
/// Gaps (in cells) bridged when finding the scrolling run of rows/columns.
const CELL_GAP: usize = 3;
/// Columns per row signature. Each entry is the mean luma of one vertical strip.
const SIG_COLS: usize = 64;
/// Mean per-sample luma difference below which a match is accepted.
const GOOD_MATCH: f32 = 12.0;
/// Gaps (in pixel rows) bridged when joining rows seen moving into one scroll area.
const MOTION_GAP: usize = 64;
/// A row counts as changed between consecutive frames above this mean difference.
const MOTION_ROW_CHANGED: f32 = 4.0;
/// A changed row counts as moved-with-the-scroll when it matches the shifted previous row this well.
const MOTION_ROW_MATCH: f32 = 5.0;
/// ...and is at least this much worse at neighbouring shifts.
const MOTION_DISTINCT: f32 = 6.0;
/// Minimum height of a section header bar, in rows.
const BAR_MIN_ROWS: usize = 8;
/// Maximum height of a section header bar, as a percentage of the list's width.
/// Bars are about 4%; the green unique spark rows of a Sparks list are 10% or more.
const BAR_MAX_HEIGHT_PCT: usize = 7;
/// Bars closer than this (in content rows) are the same bar seen in two frames.
const BAR_DEDUP: isize = 24;
/// The first bar must be within this many rows of the top of the list.
const BAR_TOP_SLACK: isize = 80;
/// Rows left above the cut-off section's bar.
const BAR_CUT_GAP: isize = 6;
/// A row whose signature varies less than this across its width counts as empty.
const BLANK_ROW_RANGE: f32 = 10.0;
/// Mean cell difference inside the scroll rectangle below which a frame counts as "not moved".
const STILL_THRESHOLD: f32 = 1.5;
/// Downsampling factor used for the coarse shift search.
const COARSE: usize = 4;
/// Extra margin kept on each side of the scrolling rectangle in the output, as 1/1000 of the width.
const CROP_MARGIN_PERMILLE: usize = 33;

#[derive(Clone)]
pub struct Frame {
    pub width: usize,
    pub height: usize,
    /// RGBA8, row-major, `width * height * 4` bytes.
    pub rgba: Vec<u8>,
}

impl Frame {
    pub fn new(width: usize, height: usize, rgba: Vec<u8>) -> Self {
        assert_eq!(rgba.len(), width * height * 4);
        Self { width, height, rgba }
    }

    pub fn row(&self, y: usize) -> &[u8] {
        let stride = self.width * 4;
        &self.rgba[y * stride..(y + 1) * stride]
    }
}

/// Grayscale copy of a frame plus a coarse grid of cell means.
struct Analysed {
    frame: Frame,
    luma: Vec<u8>,
    grid: Vec<f32>,
}

impl Analysed {
    fn new(frame: Frame) -> Self {
        let (w, h) = (frame.width, frame.height);
        let mut luma = vec![0u8; w * h];
        for (l, p) in luma.iter_mut().zip(frame.rgba.chunks_exact(4)) {
            *l = ((p[0] as u32 * 77 + p[1] as u32 * 150 + p[2] as u32 * 29) >> 8) as u8;
        }
        let (gw, gh) = (w / CELL, h / CELL);
        let mut grid = vec![0.0f32; gw * gh];
        for gy in 0..gh {
            for gx in 0..gw {
                let mut sum = 0u32;
                for y in gy * CELL..(gy + 1) * CELL {
                    let row = &luma[y * w + gx * CELL..y * w + (gx + 1) * CELL];
                    sum += row.iter().map(|&v| v as u32).sum::<u32>();
                }
                grid[gy * gw + gx] = sum as f32 / (CELL * CELL) as f32;
            }
        }
        Self { frame, luma, grid }
    }

    /// Row signatures over columns `[x0, x1)`.
    fn signature(&self, x0: usize, x1: usize) -> Signature {
        luma_signature(&self.luma, self.frame.width, self.frame.height, x0, x1)
    }
}

fn luma_signature(luma: &[u8], w: usize, h: usize, x0: usize, x1: usize) -> Signature {
    {
        let span = x1 - x0;
        let cols = SIG_COLS.min(span);
        let mut data = vec![0.0f32; h * cols];
        for y in 0..h {
            let row = &luma[y * w + x0..y * w + x1];
            for c in 0..cols {
                let a = c * span / cols;
                let b = ((c + 1) * span / cols).max(a + 1);
                let s: u32 = row[a..b].iter().map(|&v| v as u32).sum();
                data[y * cols + c] = s as f32 / (b - a) as f32;
            }
        }
        Signature { rows: h, cols, data }
    }
}

/// Per-row compact signature used for matching.
struct Signature {
    rows: usize,
    cols: usize,
    data: Vec<f32>,
}

impl Signature {
    fn row(&self, y: usize) -> &[f32] {
        &self.data[y * self.cols..(y + 1) * self.cols]
    }

    fn downsample(&self, f: usize) -> Self {
        let rows = self.rows / f;
        let mut data = vec![0.0f32; rows * self.cols];
        for y in 0..rows {
            for k in 0..f {
                let src = self.row(y * f + k);
                for (d, s) in data[y * self.cols..(y + 1) * self.cols].iter_mut().zip(src) {
                    *d += *s;
                }
            }
            for d in &mut data[y * self.cols..(y + 1) * self.cols] {
                *d /= f as f32;
            }
        }
        Self { rows, cols: self.cols, data }
    }
}

fn row_diff(a: &[f32], b: &[f32]) -> f32 {
    let mut s = 0.0f32;
    for (x, y) in a.iter().zip(b) {
        s += (x - y).abs();
    }
    s / a.len() as f32
}

/// The scrolling rectangle, in pixels: rows `[top, bottom)`, columns `[left, right)`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Rect {
    pub top: usize,
    pub bottom: usize,
    pub left: usize,
    pub right: usize,
}

impl Rect {
    pub fn height(&self) -> usize {
        self.bottom - self.top
    }
}

/// Longest run of `true` with gaps up to `gap` bridged. Returns `[start, end)`.
fn longest_run(mask: impl Iterator<Item = bool>, gap: usize) -> Option<(usize, usize)> {
    let mut best: Option<(usize, usize)> = None;
    let mut cur: Option<(usize, usize)> = None;
    let mut miss = 0usize;
    let consider = |r: (usize, usize), best: &mut Option<(usize, usize)>| {
        if best.map_or(true, |b| r.1 - r.0 > b.1 - b.0) {
            *best = Some(r);
        }
    };
    for (i, on) in mask.enumerate() {
        if on {
            cur = Some(cur.map_or((i, i + 1), |(s, _)| (s, i + 1)));
            miss = 0;
        } else if let Some(r) = cur {
            miss += 1;
            if miss > gap {
                consider(r, &mut best);
                cur = None;
            }
        }
    }
    if let Some(r) = cur {
        consider(r, &mut best);
    }
    best
}

#[derive(Clone, Copy, Debug)]
struct Shift {
    /// How many rows the content moved up from `a` to `b` (negative: moved down).
    dy: isize,
    /// Mean luma difference over the overlap at that shift.
    cost: f32,
}

impl Shift {
    fn is_good(&self) -> bool {
        self.cost < GOOD_MATCH
    }
}

/// Mean difference between `a` rows `[r+d]` and `b` rows `[r]` for r inside `[top, bottom)`.
fn cost_at(a: &Signature, b: &Signature, top: usize, bottom: usize, d: isize) -> f32 {
    let (b_start, b_end) = if d >= 0 {
        (top as isize, bottom as isize - d)
    } else {
        (top as isize - d, bottom as isize)
    };
    if b_end <= b_start {
        return f32::INFINITY;
    }
    let mut total = 0.0f32;
    for r in b_start..b_end {
        total += row_diff(a.row((r + d) as usize), b.row(r as usize));
    }
    total / (b_end - b_start) as f32
}

/// Find how far content in rows `[top, bottom)` moved between `a` and `b`.
fn estimate_shift(a: &Signature, b: &Signature, top: usize, bottom: usize) -> Shift {
    let h = bottom - top;
    let min_overlap = (h / 6).max(24).min(h);
    let max_d = (h - min_overlap) as isize;

    // Small bias toward small shifts breaks ties on repetitive lists.
    let bias = |d: isize| 0.0005 * d.unsigned_abs() as f32;

    let (ca, cb) = (a.downsample(COARSE), b.downsample(COARSE));
    let (ct, cbot) = (top.div_ceil(COARSE), bottom / COARSE);
    let cmax = max_d / COARSE as isize;
    let mut cands: Vec<(f32, isize)> = Vec::new();
    if cbot > ct + 2 {
        for d in -cmax..=cmax {
            cands.push((cost_at(&ca, &cb, ct, cbot, d) + bias(d * COARSE as isize), d * COARSE as isize));
        }
        cands.sort_by(|x, y| x.0.total_cmp(&y.0));
        cands.truncate(16);
    } else {
        cands.push((0.0, 0));
    }

    let mut best = Shift { dy: 0, cost: f32::INFINITY };
    let mut best_biased = f32::INFINITY;
    let radius = COARSE as isize + 2;
    for &(_, center) in &cands {
        for d in (center - radius).max(-max_d)..=(center + radius).min(max_d) {
            let c = cost_at(a, b, top, bottom, d);
            if c + bias(d) < best_biased {
                best_biased = c + bias(d);
                best = Shift { dy: d, cost: c };
            }
        }
    }
    best
}

pub enum PushResult {
    /// First frame of the capture.
    Started,
    /// Nothing changed since the previous frame.
    Still,
    /// Content moved; frame accepted (kept or held as candidate).
    Moved,
    /// Content moved too far between frames and the overlap was lost.
    Gap,
    /// Frame size changed or frame cap reached; capture should stop.
    Rejected(String),
}

/// Incrementally collects frames while the list is scrolled.
pub struct Collector {
    max_frames: usize,
    kept: Vec<Analysed>,
    /// Latest frame not yet kept, and its shift from the last kept frame.
    pending: Option<(Analysed, isize)>,
    first_grid: Vec<f32>,
    prev_grid: Vec<f32>,
    changed: Vec<bool>,
    grid_w: usize,
    grid_h: usize,
    /// Luma of the previous frame, for motion detection.
    prev_luma: Vec<u8>,
    /// Pixel rows that have been seen moving as part of a scroll.
    motion: Vec<bool>,
    votes: Vec<u32>,
    motion_pairs: u32,
    /// Most recent frame judged "not moved"; used as the true resting end.
    latest: Option<Analysed>,
    /// Running content offset of each kept frame (for early section detection).
    kept_off: Vec<isize>,
    /// Content positions of full-width section header bars seen so far.
    bars: Vec<isize>,
    pub gaps: usize,
}

impl Collector {
    pub fn new(max_frames: usize) -> Self {
        Self {
            max_frames,
            kept: Vec::new(),
            pending: None,
            first_grid: Vec::new(),
            prev_grid: Vec::new(),
            changed: Vec::new(),
            grid_w: 0,
            grid_h: 0,
            prev_luma: Vec::new(),
            motion: Vec::new(),
            votes: Vec::new(),
            motion_pairs: 0,
            latest: None,
            kept_off: Vec::new(),
            bars: Vec::new(),
            gaps: 0,
        }
    }

    pub fn kept_count(&self) -> usize {
        self.kept.len() + self.pending.is_some() as usize
    }

    /// Columns where anything changed at all (pixels, `[left, right)`).
    fn changed_columns(&self, rows: Option<(usize, usize)>) -> Option<(usize, usize)> {
        let gw = self.grid_w;
        if gw == 0 {
            return None;
        }
        let (gy0, gy1) = rows.map_or((0, self.grid_h), |(t, b)| (t / CELL, b.div_ceil(CELL).min(self.grid_h)));
        let need = ((gy1 - gy0) / 5).max(2);
        let col_on = (0..gw).map(|gx| (gy0..gy1).filter(|&gy| self.changed[gy * gw + gx]).count() >= need);
        let (gx0, gx1) = longest_run(col_on, CELL_GAP)?;
        Some((gx0 * CELL, gx1 * CELL))
    }

    /// The rectangle that scrolls: rows actually seen moving with the content
    /// (not merely changing, so animated banners and effects are excluded),
    /// and the columns that change within those rows.
    pub fn region(&self) -> Option<Rect> {
        let (top, bottom) = longest_run(self.motion.iter().copied(), MOTION_GAP)?;
        let (left, right) = self
            .changed_columns(Some((top, bottom)))
            .or_else(|| self.changed_columns(None))?;
        let rect = Rect { top, bottom, left, right };
        // Ignore tiny areas.
        (rect.height() >= 48 && rect.right - rect.left >= 48).then_some(rect)
    }

    /// Compare `new` with the previous frame. If part of the screen scrolled,
    /// mark the rows that moved with it.
    fn detect_motion(&mut self, new: &Analysed) {
        let Some((x0, x1)) = self.changed_columns(None) else { return };
        let (w, h) = (new.frame.width, new.frame.height);
        let prev = luma_signature(&self.prev_luma, w, h, x0, x1);
        let cur = new.signature(x0, x1);
        let changed: Vec<usize> =
            (0..h).filter(|&r| row_diff(cur.row(r), prev.row(r)) > MOTION_ROW_CHANGED).collect();
        if changed.len() < 16 {
            return;
        }
        let min_rows = (changed.len() / 4).max(16);
        let cost = |d: isize, step: usize| -> f32 {
            let (mut sum, mut n) = (0.0f32, 0usize);
            for &r in changed.iter().step_by(step) {
                let src = r as isize + d;
                if src >= 0 && (src as usize) < h {
                    sum += row_diff(cur.row(r), prev.row(src as usize));
                    n += 1;
                }
            }
            if n * step < min_rows { f32::INFINITY } else { sum / n as f32 }
        };
        let hi = h as isize - 1;
        let mut best = (f32::INFINITY, 0isize);
        for d in (-hi..=hi).filter(|&d| d != 0) {
            let c = cost(d, 3);
            if c < best.0 {
                best = (c, d);
            }
        }
        let center = best.1;
        let mut best = (f32::INFINITY, 0isize);
        for d in (center - 3..=center + 3).filter(|&d| d != 0 && d.abs() <= hi) {
            let c = cost(d, 1);
            if c < best.0 {
                best = (c, d);
            }
        }
        let d = best.1;
        if !best.0.is_finite() || d == 0 {
            return;
        }
        // A row moved with the scroll if it matches the previous frame at this
        // shift, clearly better than at nearby shifts or not moving. Flat rows
        // and animation (pulsing, shines) fail this and get no vote.
        let is_changed = {
            let mut m = vec![false; h];
            for &r in &changed {
                m[r] = true;
            }
            m
        };
        let diff_at = |r: usize, dd: isize| -> f32 {
            let src = r as isize + dd;
            if src >= 0 && (src as usize) < h { row_diff(cur.row(r), prev.row(src as usize)) } else { f32::INFINITY }
        };
        for &r in &changed {
            let src = r as isize + d;
            if src < 0 || src as usize >= h || !is_changed[src as usize] {
                continue;
            }
            let m = diff_at(r, d);
            let others = diff_at(r, 0).min(diff_at(r, d - 6)).min(diff_at(r, d + 6));
            if m < MOTION_ROW_MATCH && m + MOTION_DISTINCT < others {
                self.votes[r] += 1;
                self.votes[src as usize] += 1;
            }
        }
        self.motion_pairs += 1;
        let need = (self.motion_pairs / 8).max(1);
        for (m, &v) in self.motion.iter_mut().zip(&self.votes) {
            *m = v >= need;
        }
    }

    fn grid_diff(&self, a: &[f32], b: &[f32], rect: Option<Rect>) -> f32 {
        let gw = self.grid_w;
        let (gy0, gy1, gx0, gx1) = match rect {
            Some(r) => (r.top / CELL, r.bottom / CELL, r.left / CELL, r.right / CELL),
            None => (0, self.grid_h, 0, gw),
        };
        let mut s = 0.0;
        for gy in gy0..gy1 {
            for gx in gx0..gx1 {
                s += (a[gy * gw + gx] - b[gy * gw + gx]).abs();
            }
        }
        s / ((gy1 - gy0) * (gx1 - gx0)).max(1) as f32
    }

    pub fn push(&mut self, frame: Frame) -> PushResult {
        let new = Analysed::new(frame);
        self.latest = None;
        if self.kept.is_empty() {
            self.grid_w = new.frame.width / CELL;
            self.grid_h = new.frame.height / CELL;
            self.changed = vec![false; self.grid_w * self.grid_h];
            self.first_grid = new.grid.clone();
            self.prev_grid = new.grid.clone();
            self.prev_luma = new.luma.clone();
            self.motion = vec![false; new.frame.height];
            self.votes = vec![0; new.frame.height];
            self.kept_off.push(0);
            self.kept.push(new);
            return PushResult::Started;
        }
        let first = &self.kept[0].frame;
        if new.frame.height != first.height || new.frame.width != first.width {
            return PushResult::Rejected("The game window changed size during capture.".into());
        }

        for (c, (f, n)) in self.changed.iter_mut().zip(self.first_grid.iter().zip(&new.grid)) {
            if (f - n).abs() > CELL_THRESHOLD {
                *c = true;
            }
        }
        self.detect_motion(&new);
        self.prev_luma.clone_from(&new.luma);
        let region = self.region();
        let still = self.grid_diff(&self.prev_grid, &new.grid, region) < STILL_THRESHOLD;
        self.prev_grid = new.grid.clone();
        let Some(rect) = region else {
            // Only small things animated; nothing is scrolling yet.
            self.latest = Some(new);
            return PushResult::Still;
        };
        if still {
            self.latest = Some(new);
            return PushResult::Still;
        }

        let new_sig = new.signature(rect.left, rect.right);
        let shift_from_last = |kept: &[Analysed]| {
            let last = kept.last().unwrap();
            estimate_shift(&last.signature(rect.left, rect.right), &new_sig, rect.top, rect.bottom)
        };
        let mut shift = shift_from_last(&self.kept);
        // Scrolling turned back (or bounced): keep the candidate so the
        // furthest point reached isn't lost.
        if shift.is_good() && shift.dy != 0 {
            if let Some(&(_, pdy)) = self.pending.as_ref() {
                if pdy.signum() != shift.dy.signum() || shift.dy.abs() < pdy.abs() {
                    let (p, pdy) = self.pending.take().unwrap();
                    if let r @ PushResult::Rejected(_) = self.keep(p, pdy, rect) {
                        return r;
                    }
                    shift = shift_from_last(&self.kept);
                }
            }
        }
        if shift.is_good() {
            if shift.dy == 0 {
                self.latest = Some(new);
            return PushResult::Still;
            }
            if shift.dy.unsigned_abs() >= rect.height() / 2 {
                return self.keep(new, shift.dy, rect);
            }
            self.pending = Some((new, shift.dy));
            return PushResult::Moved;
        }

        // Overlap with the last kept frame was lost. Fall back to the most
        // recent good candidate, then try again.
        if let Some((p, pdy)) = self.pending.take() {
            if let r @ PushResult::Rejected(_) = self.keep(p, pdy, rect) {
                return r;
            }
            let s = shift_from_last(&self.kept);
            if s.is_good() && s.dy != 0 {
                self.pending = Some((new, s.dy));
                return PushResult::Moved;
            }
        }
        self.gaps += 1;
        match self.keep(new, rect.height() as isize, rect) {
            PushResult::Moved => PushResult::Gap,
            r => r,
        }
    }

    /// Keep a frame that moved `dy` rows from the last kept one.
    fn keep(&mut self, k: Analysed, dy: isize, rect: Rect) -> PushResult {
        if self.kept.len() >= self.max_frames {
            return PushResult::Rejected(format!(
                "Reached the {}-frame limit; saving what was captured.",
                self.max_frames
            ));
        }
        let off = self.kept_off.last().copied().unwrap_or(0) + dy;
        // The first frame was kept before the list area was known: scan it now.
        let mut found: Vec<isize> = Vec::new();
        if self.kept.len() == 1 {
            found.extend(section_bars(&self.kept[0].frame, rect).into_iter().map(|b| b as isize));
        }
        found.extend(section_bars(&k.frame, rect).into_iter().map(|b| off + b as isize));
        for pos in found {
            if !self.bars.iter().any(|&x| (x - pos).abs() < BAR_DEDUP) {
                self.bars.push(pos);
                self.bars.sort_unstable();
            }
        }
        if std::env::var_os("LONGSHOT_DEBUG").is_some() {
            eprintln!("keep off={off} rect={rect:?} local bars={:?} all={:?}", section_bars(&k.frame, rect), self.bars);
        }
        self.kept_off.push(off);
        self.kept.push(k);
        self.pending = None;
        PushResult::Moved
    }

    /// True once the capture has scrolled into a second full-width section
    /// header after one at the very top of the list (the Inspiration tab's
    /// "Inspiration History" after "Sparks"). Capturing can stop here.
    pub fn reached_trailing_section(&self) -> bool {
        trailing_section_cut(&self.bars, 0).is_some()
    }

    /// Stitch everything collected so far. If nothing scrolled, returns the
    /// first frame as a normal screenshot. `None` only if no frame arrived.
    pub fn finish(mut self, max_height: usize) -> Option<Stitched> {
        if let Some((p, _)) = self.pending.take() {
            if self.kept.len() < self.max_frames {
                self.kept.push(p);
            }
        }
        // The capture usually ends on frames judged "not moved" that are
        // dropped, but small moves at the very end still count: always end on
        // the final resting frame.
        if let (Some(latest), Some(rect)) = (self.latest.take(), self.region()) {
            let last = self.kept.last().unwrap();
            let s = estimate_shift(
                &last.signature(rect.left, rect.right),
                &latest.signature(rect.left, rect.right),
                rect.top,
                rect.bottom,
            );
            if s.is_good() && s.dy != 0 && self.kept.len() < self.max_frames {
                self.kept.push(latest);
            }
        }
        let rect = match self.region() {
            Some(r) if self.kept.len() >= 2 => r,
            _ => {
                let mut image = self.kept.into_iter().next()?.frame;
                for px in image.rgba.chunks_exact_mut(4) {
                    px[3] = 255;
                }
                return Some(Stitched { image, truncated: false, scrolled: false });
            }
        };
        let sigs: Vec<Signature> = self.kept.iter().map(|k| k.signature(rect.left, rect.right)).collect();
        let mut offsets = vec![0isize];
        for w in sigs.windows(2) {
            let s = estimate_shift(&w[0], &w[1], rect.top, rect.bottom);
            let dy = if s.is_good() { s.dy } else { rect.height() as isize };
            if std::env::var_os("LONGSHOT_DEBUG").is_some() {
                eprintln!("pair dy={} cost={:.2} rect={:?}", s.dy, s.cost, rect);
            }
            offsets.push(offsets.last().unwrap() + dy);
        }
        // Elastic bounce: lists spring a little past their end (or start) and
        // back. Frames caught mid-bounce show empty space that isn't part of
        // the list, so the resting first/last frames define the ends.
        let rh = rect.height() as isize;
        let (first_off, last_off) = (offsets[0], *offsets.last().unwrap());
        let (min_off, max_off) = (*offsets.iter().min().unwrap(), *offsets.iter().max().unwrap());
        // Only clip when the extra area is empty, so scrolling back on purpose keeps its content.
        let blank = |k: usize, from: isize, to: isize| -> bool {
            (from.max(0)..to.min(rh)).all(|local| {
                let row = sigs[k].row(rect.top + local as usize);
                let (mn, mx) = row.iter().fold((f32::MAX, f32::MIN), |(a, b), &v| (a.min(v), b.max(v)));
                mx - mn < BLANK_ROW_RANGE
            })
        };
        let k_max = offsets.iter().position(|&o| o == max_off).unwrap();
        let k_min = offsets.iter().position(|&o| o == min_off).unwrap();
        let hi = if max_off > last_off && max_off - last_off <= rh / 4 && blank(k_max, last_off + rh - max_off, rh) {
            last_off
        } else {
            max_off
        };
        let lo = if min_off < first_off && first_off - min_off <= rh / 4 && blank(k_min, 0, first_off - min_off) {
            first_off
        } else {
            min_off
        };
        if std::env::var_os("LONGSHOT_DEBUG").is_some() {
            eprintln!("offsets {offsets:?} clip to [{lo}, {hi}]");
        }
        // Inspiration tab: leave out "Inspiration History" (a second section
        // header bar after the one at the top of the list).
        let mut bars: Vec<isize> = Vec::new();
        for (k, f) in self.kept.iter().enumerate() {
            for b in section_bars(&f.frame, rect) {
                let pos = offsets[k] + b as isize;
                if !bars.iter().any(|&x| (x - pos).abs() < BAR_DEDUP) {
                    bars.push(pos);
                }
            }
        }
        bars.sort_unstable();
        let mut content_end = hi + rh;
        if let Some(cut) = trailing_section_cut(&bars, lo) {
            content_end = content_end.min(cut);
        }
        if std::env::var_os("LONGSHOT_DEBUG").is_some() {
            eprintln!("section bars {bars:?} content end {content_end}");
        }
        let frames: Vec<Frame> = self.kept.into_iter().map(|k| k.frame).collect();
        Some(composite(&frames, &offsets, rect, max_height, lo, content_end))
    }
}

/// Local rows (inside `rect`) where a full-width green section header bar
/// starts, like "Sparks" or "Inspiration History". Bars cut by the edge of the
/// list are ignored, and so are green list rows (unique sparks), which are
/// taller than a bar.
fn section_bars(frame: &Frame, rect: Rect) -> Vec<usize> {
    let width = rect.right - rect.left;
    let green_pct = |y: usize| {
        let row = &frame.row(y)[rect.left * 4..rect.right * 4];
        let green = row
            .chunks_exact(4)
            .filter(|p| {
                let (r, g, b) = (p[0] as i32, p[1] as i32, p[2] as i32);
                g > r + 40 && g > b + 60
            })
            .count();
        green * 100 / width
    };
    let mut out = Vec::new();
    // Current green run: its first row, and how many of its rows are mostly green.
    // The run itself uses a low threshold so that text and stars on a green
    // list row don't split it into pieces as short as a bar.
    let mut run: Option<(usize, usize)> = None;
    for y in rect.top..=rect.bottom {
        let pct = if y < rect.bottom { green_pct(y) } else { 0 };
        if pct >= 20 {
            let (_, full) = run.get_or_insert((y, 0));
            *full += (pct >= 60) as usize;
        } else if let Some((s, full)) = run.take() {
            let short = (y - s) * 100 <= width * BAR_MAX_HEIGHT_PCT;
            if full >= BAR_MIN_ROWS && short && s > rect.top && y < rect.bottom {
                out.push(s - rect.top);
            }
        }
    }
    out
}

/// If the list starts with a section bar and a second one follows, the
/// content position to cut at (just above the second bar).
fn trailing_section_cut(bars: &[isize], list_start: isize) -> Option<isize> {
    match bars {
        [first, second, ..] if first - list_start <= BAR_TOP_SLACK => Some(second - BAR_CUT_GAP),
        _ => None,
    }
}

pub struct Stitched {
    pub image: Frame,
    pub truncated: bool,
    /// False when nothing scrolled and `image` is a single full frame.
    pub scrolled: bool,
}

/// Place each frame's scrolling rows at its offset, cropped to the scrolling
/// rectangle plus a small margin. For each output row, use the frame where
/// that row sat closest to the middle of the rectangle, which avoids edge
/// fades. Rows above come from the first frame, rows below from the last.
fn composite(frames: &[Frame], offsets: &[isize], rect: Rect, max_height: usize, min_y: isize, content_end: isize) -> Stitched {
    let first = &frames[0];
    let last = frames.last().unwrap();
    let (w, h) = (first.width, first.height);
    let margin = (w * CROP_MARGIN_PERMILLE / 1000).max(8);
    let x0 = rect.left.saturating_sub(margin);
    let x1 = (rect.right + margin).min(w);
    let out_w = x1 - x0;

    let rh = rect.height() as isize;
    let content = (content_end - min_y).max(1) as usize;
    let header = rect.top;
    let footer = h - rect.bottom;
    let mut content_rows = content;
    let mut truncated = false;
    if header + content + footer > max_height {
        truncated = true;
        content_rows = max_height.saturating_sub(header + footer);
    }
    let total = header + content_rows + footer;

    let ostride = out_w * 4;
    let mut out = vec![0u8; total * ostride];
    let mut put = |dst_y: usize, src: &Frame, src_y: usize| {
        let row = &src.row(src_y)[x0 * 4..x1 * 4];
        out[dst_y * ostride..(dst_y + 1) * ostride].copy_from_slice(row);
    };
    for y in 0..header {
        put(y, first, y);
    }
    let mid = rh / 2;
    for c in 0..content_rows {
        let p = c as isize + min_y;
        let mut best: Option<(isize, usize)> = None;
        for (k, &y) in offsets.iter().enumerate() {
            let local = p - y;
            if (0..rh).contains(&local) {
                let dist = (local - mid).abs();
                if best.map_or(true, |(bd, _)| dist < bd) {
                    best = Some((dist, k));
                }
            }
        }
        if let Some((_, k)) = best {
            put(header + c, &frames[k], rect.top + (p - offsets[k]) as usize);
        }
    }
    for i in 0..footer {
        put(header + content_rows + i, last, rect.bottom + i);
    }
    for px in out.chunks_exact_mut(4) {
        px[3] = 255;
    }
    Stitched { image: Frame::new(out_w, total, out), truncated, scrolled: true }
}

pub fn encode_png(frame: &Frame, path: &std::path::Path) -> Result<(), String> {
    let file = std::fs::File::create(path).map_err(|e| format!("create {}: {e}", path.display()))?;
    let mut enc = png::Encoder::new(std::io::BufWriter::new(file), frame.width as u32, frame.height as u32);
    enc.set_color(png::ColorType::Rgba);
    enc.set_depth(png::BitDepth::Eight);
    enc.set_compression(png::Compression::Fast);
    let mut writer = enc.write_header().map_err(|e| e.to_string())?;
    writer.write_image_data(&frame.rgba).map_err(|e| e.to_string())?;
    Ok(())
}

/// 32-bit bottom-up Windows DIB (BITMAPINFOHEADER + BGRA rows), as used by
/// the clipboard's CF_DIB format.
pub fn dib_bytes(img: &Frame) -> Vec<u8> {
    let (w, h) = (img.width, img.height);
    let mut out = Vec::with_capacity(40 + w * h * 4);
    let header: [u32; 10] = [40, w as u32, h as u32, 1 | (32 << 16), 0, (w * h * 4) as u32, 2835, 2835, 0, 0];
    for v in header {
        out.extend_from_slice(&v.to_le_bytes());
    }
    for y in (0..h).rev() {
        for px in img.rgba[y * w * 4..(y + 1) * w * 4].chunks_exact(4) {
            out.extend_from_slice(&[px[2], px[1], px[0], 255]);
        }
    }
    out
}
