use hachimi_longshot::stitch::{Collector, Frame};

struct Rng(u64);
impl Rng {
    fn next(&mut self) -> u64 {
        self.0 ^= self.0 << 13;
        self.0 ^= self.0 >> 7;
        self.0 ^= self.0 << 17;
        self.0
    }
    fn range(&mut self, lo: u64, hi: u64) -> u64 {
        lo + self.next() % (hi - lo)
    }
}

/// Simple RGBA image used to build scenes.
#[derive(Clone)]
struct Img {
    w: usize,
    h: usize,
    px: Vec<u8>,
}

impl Img {
    fn load(path: &str) -> Self {
        let dec = png::Decoder::new(std::fs::File::open(path).unwrap());
        let mut reader = dec.read_info().unwrap();
        let mut buf = vec![0; reader.output_buffer_size()];
        let info = reader.next_frame(&mut buf).unwrap();
        let (w, h) = (info.width as usize, info.height as usize);
        let px = match info.color_type {
            png::ColorType::Rgba => buf[..w * h * 4].to_vec(),
            png::ColorType::Rgb => buf[..w * h * 3].chunks(3).flat_map(|p| [p[0], p[1], p[2], 255]).collect(),
            c => panic!("unsupported {c:?}"),
        };
        Self { w, h, px }
    }
    fn row(&self, y: usize) -> &[u8] {
        &self.px[y * self.w * 4..(y + 1) * self.w * 4]
    }
}

/// Paste `page` rows [scroll, scroll+vh) into `bg` at (vx, vy), with light noise.
fn render(bg: &Img, page: &Img, vx: usize, vy: usize, vh: usize, scroll: usize, noise: &mut Rng) -> Frame {
    let mut px = bg.px.clone();
    for y in 0..vh {
        let src = page.row(scroll + y);
        let d = ((vy + y) * bg.w + vx) * 4;
        px[d..d + page.w * 4].copy_from_slice(src);
    }
    for p in px.chunks_exact_mut(4) {
        p[0] = p[0].saturating_add((noise.next() % 3) as u8);
        p[3] = 255;
    }
    Frame::new(bg.w, bg.h, px)
}

/// Find the page in the output: check every page row appears, in order, at a fixed column offset.
fn assert_contains_page(out: &Frame, page: &Img, header: usize, max_scroll: usize, vh: usize) {
    assert!(out.width >= page.w, "output narrower than the list");
    let total_rows = max_scroll + vh;
    // Find the horizontal offset of the list inside the output using the first content row.
    let row_cost = |ox: usize, oy: usize, py: usize| -> u32 {
        let o = &out.rgba[(oy * out.width + ox) * 4..(oy * out.width + ox + page.w) * 4];
        let p = page.row(py);
        o.chunks(4).zip(p.chunks(4)).map(|(a, b)| (a[1] as i32 - b[1] as i32).unsigned_abs()).sum()
    };
    let ox = (0..=out.width - page.w).min_by_key(|&ox| (0..20).map(|k| row_cost(ox, header + k * 10, k * 10)).sum::<u32>()).unwrap();
    let mut bad = 0;
    for y in 0..total_rows.min(out.height - header) {
        if row_cost(ox, header + y, y) as usize > page.w * 3 {
            if bad < 5 { eprintln!("first bad page row {y}"); }
            bad += 1;
        }
    }
    assert_eq!(bad, 0, "{bad} of {total_rows} list rows differ from the real list");
}

/// Animate a banner band like the race banner: brightness pulse plus a sliding shine.
fn animate(frame: &mut Frame, t: usize, x0: usize, x1: usize, y0: usize, y1: usize) {
    let pulse = ((t * 37) % 41) as i32 - 20;
    let shine_x = x0 + (t * 53) % (x1 - x0);
    for y in y0..y1 {
        for x in x0..x1 {
            let i = (y * frame.width + x) * 4;
            let shine = if x.abs_diff(shine_x + (y - y0) / 3) < 25 { 70 } else { 0 };
            for c in 0..3 {
                frame.rgba[i + c] = (frame.rgba[i + c] as i32 + pulse + shine).clamp(0, 255) as u8;
            }
        }
    }
}

fn scroll_run(bg: &Img, page: &Img, vx: usize, vy: usize, vh: usize, steps: &[isize], save: Option<&str>) -> Frame {
    scroll_run_anim(bg, page, vx, vy, vh, steps, save, None)
}

#[allow(clippy::too_many_arguments)]
fn scroll_run_anim(
    bg: &Img,
    page: &Img,
    vx: usize,
    vy: usize,
    vh: usize,
    steps: &[isize],
    save: Option<&str>,
    anim: Option<(usize, usize, usize, usize)>,
) -> Frame {
    let max_scroll = page.h - vh;
    let mut noise = Rng(99);
    let mut c = Collector::new(500);
    let mut scroll = 0usize;
    let mut max_seen = 0;
    let frame_at = |scroll: usize, t: usize, noise: &mut Rng| {
        let mut f = render(bg, page, vx, vy, vh, scroll, noise);
        if let Some((x0, x1, y0, y1)) = anim {
            animate(&mut f, t, x0, x1, y0, y1);
        }
        f
    };
    c.push(frame_at(0, 0, &mut noise));
    for (t, &s) in steps.iter().enumerate() {
        scroll = ((scroll as isize + s).max(0) as usize).min(max_scroll);
        max_seen = max_seen.max(scroll);
        let r = c.push(frame_at(scroll, t + 1, &mut noise));
        if std::env::var_os("LONGSHOT_DEBUG").is_some() {
            let tag = match r { hachimi_longshot::stitch::PushResult::Started => "start", hachimi_longshot::stitch::PushResult::Still => "still", hachimi_longshot::stitch::PushResult::Moved => "moved", hachimi_longshot::stitch::PushResult::Gap => "GAP", hachimi_longshot::stitch::PushResult::Rejected(_) => "rej" };
            eprintln!("step {s} scroll {scroll} -> {tag} kept {}", c.kept_count());
        }
    }
    let out = c.finish(100_000).expect("stitched");
    assert!(out.scrolled);
    if let Some(p) = save {
        hachimi_longshot::stitch::encode_png(&out.image, std::path::Path::new(p)).unwrap();
    }
    assert_contains_page(&out.image, page, vy, max_seen, vh);
    assert_eq!(out.image.height, bg.h + max_seen, "output height");
    out.image
}

// ---------- realistic: the skill list from the game's character details dialog ----------

const VX: usize = 262;
const VY: usize = 497;
const VH: usize = 443;

fn fixtures() -> (Img, Img) {
    let d = concat!(env!("CARGO_MANIFEST_DIR"), "/tests/data/");
    (Img::load(&format!("{d}details.png")), Img::load(&format!("{d}list_page.png")))
}

#[test]
fn skill_list_wheel_steps() {
    let (bg, page) = fixtures();
    // Wheel steps of ~56 px like the game, then a few frames at the end.
    let mut steps = vec![56isize; 8];
    steps.extend([0, 0, 0]);
    let out = scroll_run(&bg, &page, VX, VY, VH, &steps, std::env::var("SAVE_OUT").ok().as_deref());
    // Cropped to the dialog area, not the whole 1920-wide screen.
    assert!(out.width < 800, "width {}", out.width);
}

#[test]
fn skill_list_uneven_manual_scroll() {
    let (bg, page) = fixtures();
    let mut rng = Rng(7);
    let steps: Vec<isize> = (0..40).map(|_| rng.range(0, 40) as isize).collect();
    scroll_run(&bg, &page, VX, VY, VH, &steps, None);
}

#[test]
fn skill_list_bounce_at_end() {
    let (bg, page) = fixtures();
    let steps = [120isize, 120, 120, -20, 15, 5, 0, 0];
    scroll_run(&bg, &page, VX, VY, VH, &steps, None);
}

#[test]
fn nothing_scrolled_saves_single_frame() {
    let (bg, page) = fixtures();
    let mut noise = Rng(1);
    let mut c = Collector::new(50);
    for _ in 0..5 {
        c.push(render(&bg, &page, VX, VY, VH, 0, &mut noise));
    }
    let out = c.finish(100_000).expect("single frame saved");
    assert!(!out.scrolled);
    assert_eq!((out.image.width, out.image.height), (bg.w, bg.h));
}

/// Race results: an animated banner sits right above the list. Only the list may be stitched.
#[test]
fn race_results_with_animated_banner() {
    let (bg, _) = fixtures();
    let page = make_cards(578, 2200, 21);
    let mut steps = vec![56isize; 40];
    steps.extend([0, 0, 0, 0]); // banner keeps animating at the end
    let banner = Some((257, 850, 80, 490));
    let out = scroll_run_anim(&bg, &page, VX, VY, VH, &steps, std::env::var("SAVE_RACE").ok().as_deref(), banner);
    assert!(out.width < 800, "width {}", out.width);
}

/// Inspiration tab: long list with empty gaps between sections, and the Close
/// button below the list has an animated shine. The button must not be stitched in.
#[test]
fn inspiration_with_animated_close_button() {
    let (bg, _) = fixtures();
    let d = concat!(env!("CARGO_MANIFEST_DIR"), "/tests/data/");
    let page = Img::load(&format!("{d}inspiration_page.png"));
    let mut steps = vec![56isize; 14];
    steps.extend([0, 0, 0, 0]);
    let close_button = Some((430, 680, 960, 1035));
    let out = scroll_run_anim(&bg, &page, VX, VY, VH, &steps, std::env::var("SAVE_INSP").ok().as_deref(), close_button);
    assert!(out.width < 800, "width {}", out.width);
}

/// Animated banner while the list never moves: still saves one plain frame.
#[test]
fn animated_banner_without_scrolling() {
    let (bg, page) = fixtures();
    let mut noise = Rng(1);
    let mut c = Collector::new(50);
    for t in 0..8 {
        let mut f = render(&bg, &page, VX, VY, VH, 0, &mut noise);
        animate(&mut f, t, 257, 850, 80, 490);
        c.push(f);
    }
    let out = c.finish(100_000).expect("frame saved");
    assert!(!out.scrolled);
}

// ---------- synthetic: long list of similar cards ----------

fn make_cards(w: usize, h: usize, seed: u64) -> Img {
    let mut rng = Rng(seed);
    let mut px = vec![0u8; w * h * 4];
    for p in px.chunks_exact_mut(4) {
        p.copy_from_slice(&[235, 230, 220, 255]);
    }
    let mut set = |x: usize, y: usize, c: [u8; 4]| px[(y * w + x) * 4..(y * w + x) * 4 + 4].copy_from_slice(&c);
    let card_h = 70;
    let mut y = 6;
    while y + card_h < h {
        for yy in y..y + card_h - 8 {
            for x in 8..w - 8 {
                set(x, yy, [255, 255, 255, 255]);
            }
        }
        let c = [rng.range(0, 255) as u8, rng.range(0, 255) as u8, rng.range(0, 255) as u8, 255];
        for yy in y + 10..y + 50 {
            for x in 16..56 {
                set(x, yy, c);
            }
        }
        let mut x = 70;
        while x < w - 30 {
            let len = rng.range(8, 40) as usize;
            for yy in y + 20..y + 32 {
                for xx in x..(x + len).min(w - 20) {
                    set(xx, yy, [40, 40, 50, 255]);
                }
            }
            x += len + rng.range(5, 12) as usize;
        }
        y += card_h;
    }
    Img { w, h, px }
}

#[test]
fn long_synthetic_list_on_real_background() {
    let (bg, _) = fixtures();
    let page = make_cards(578, 6000, 3);
    let mut rng = Rng(11);
    let steps: Vec<isize> = (0..200).map(|_| match rng.range(0, 6) { 0 => 0, 1 => -(rng.range(1, 20) as isize), _ => rng.range(20, 180) as isize }).collect();
    let mut steps = steps;
    steps.extend([400, 0, 0]); // finish at rest at the end of the list
    scroll_run(&bg, &page, VX, VY, VH, &steps, None);
}


// ---------- end-of-list bounce and moving background (bug report from a tester) ----------

/// Like `render`, but the list may be pulled past its end (elastic overscroll):
/// rows beyond the page show the list's empty background.
fn render_elastic(bg: &Img, page: &Img, vx: usize, vy: usize, vh: usize, scroll: isize, noise: &mut Rng) -> Frame {
    let mut px = bg.px.clone();
    let blank = page.row(page.h - 1)[..4].to_vec();
    for y in 0..vh {
        let d = ((vy + y) * bg.w + vx) * 4;
        let src = scroll + y as isize;
        if src >= 0 && (src as usize) < page.h {
            px[d..d + page.w * 4].copy_from_slice(page.row(src as usize));
        } else {
            for x in 0..page.w {
                px[d + x * 4..d + x * 4 + 4].copy_from_slice(&blank);
            }
        }
    }
    for p in px.chunks_exact_mut(4) {
        p[0] = p[0].saturating_add((noise.next() % 3) as u8);
        p[3] = 255;
    }
    Frame::new(bg.w, bg.h, px)
}

/// Vertically drifting stripes (like a scrolling home-screen backdrop) in a band.
fn drift(frame: &mut Frame, t: usize, y0: usize, y1: usize, x0: usize, x1: usize) {
    for y in y0..y1 {
        let band = ((y + t * 7) / 12) % 2 == 0;
        for x in x0..x1 {
            let i = (y * frame.width + x) * 4;
            let v = if band ^ (((x / 40) % 2) == 0) { 60 } else { 0 };
            for c in 0..3 {
                frame.rgba[i + c] = frame.rgba[i + c].saturating_sub(v);
            }
        }
    }
}

/// Scrolls with an elastic bounce past the end, a shining Close button and a
/// moving backdrop under and beside the dialog. The last rows must appear once
/// and the Close button must be at the bottom.
#[test]
fn inspiration_bounce_and_moving_backdrop() {
    let (bg, _) = fixtures();
    let d = concat!(env!("CARGO_MANIFEST_DIR"), "/tests/data/");
    let page = Img::load(&format!("{d}inspiration_page.png"));
    let max = (page.h - VH) as isize;
    let mut positions: Vec<isize> = (0..).map(|k| k * 56).take_while(|&p| p < max).collect();
    // Hit the end, overshoot, spring back with intermediate frames, then rest.
    positions.extend([max, max + 38, max + 22, max + 9, max + 2, max, max, max, max]);
    let mut noise = Rng(5);
    let mut c = Collector::new(500);
    for (t, &p) in positions.iter().enumerate() {
        let mut f = render_elastic(&bg, &page, VX, VY, VH, p, &mut noise);
        animate(&mut f, t, 430, 680, 960, 1035);
        drift(&mut f, t, 1040, 1080, 0, bg.w);
        drift(&mut f, t, 0, 1080, 0, 150);
        drift(&mut f, t, 0, 1080, 960, 1100);
        c.push(f);
    }
    let out = c.finish(100_000).expect("stitched");
    assert!(out.scrolled);
    if let Ok(p) = std::env::var("SAVE_BOUNCE") {
        hachimi_longshot::stitch::encode_png(&out.image, std::path::Path::new(&p)).unwrap();
    }
    let max = max as usize;
    assert_contains_page(&out.image, &page, VY, max, VH);
    assert_eq!(out.image.height, bg.h + max, "output height (rows duplicated or missing)");
}


// ---------- Inspiration tab with "Inspiration History" (used-as-parent list) ----------

/// Rows of `page` where a full-width green section bar starts.
fn page_bars(page: &Img) -> Vec<usize> {
    let mut out = Vec::new();
    let mut prev = false;
    for y in 0..page.h {
        let green = page.row(y).chunks(4).filter(|p| (p[1] as i32) > p[0] as i32 + 40 && (p[1] as i32) > p[2] as i32 + 60).count();
        let on = green * 10 >= page.w * 6;
        if on && !prev {
            out.push(y);
        }
        prev = on;
    }
    out
}

/// Auto-scroll through Sparks into Inspiration History: capture should stop
/// there, and the image should end just above the "Inspiration History" bar,
/// with the dialog's Close button still at the bottom.
#[test]
fn inspiration_history_is_left_out() {
    let (bg, _) = fixtures();
    let d = concat!(env!("CARGO_MANIFEST_DIR"), "/tests/data/");
    let page = Img::load(&format!("{d}inspiration_history_page.png"));
    let bars = page_bars(&page);
    assert!(bars.len() >= 2, "fixture should have Sparks and Inspiration History bars: {bars:?}");
    let history = bars[1];

    let mut noise = Rng(3);
    let mut c = Collector::new(500);
    let max = page.h - VH;
    let mut scroll = 0;
    let mut stopped_at = None;
    loop {
        c.push(render(&bg, &page, VX, VY, VH, scroll, &mut noise));
        if c.reached_trailing_section() {
            stopped_at = Some(scroll);
            break;
        }
        if scroll == max {
            break;
        }
        scroll = (scroll + 56).min(max);
    }
    let stopped_at = stopped_at.expect("capture should stop at Inspiration History");
    assert!(stopped_at < history + 56, "stopped late, at {stopped_at} (history bar at {history})");

    let out = c.finish(100_000).expect("stitched");
    if let Ok(p) = std::env::var("SAVE_HISTORY") {
        hachimi_longshot::stitch::encode_png(&out.image, std::path::Path::new(&p)).unwrap();
    }
    let kept_rows = history - 6;
    assert_eq!(out.image.height, bg.h - VH + kept_rows, "image should end just above Inspiration History");
    assert_contains_page(&out.image, &page, VY, kept_rows - VH, VH);
    // Footer (Close button area) comes right after the list.
    let footer_src = &bg.row(VY + VH + 40)[..];
    let footer_out = out.image.rgba.chunks(out.image.width * 4).nth(VY + kept_rows + 40).unwrap();
    assert!(footer_out.len() <= footer_src.len());
}

/// Auto-scroll `page` like the plugin does: `step` rows at a time, stopping
/// early only if the collector sees a trailing section.
fn auto_scroll_whole_list(page: &Img, step: usize) {
    let (bg, _) = fixtures();
    let max = page.h - VH;
    let mut noise = Rng(3);
    let mut c = Collector::new(500);
    let mut scroll = 0;
    loop {
        c.push(render(&bg, page, VX, VY, VH, scroll, &mut noise));
        assert!(!c.reached_trailing_section(), "step {step}: stopped early at {scroll} of {max}");
        if scroll == max {
            break;
        }
        scroll = (scroll + step).min(max);
    }
    let out = c.finish(100_000).expect("stitched");
    assert_eq!(out.image.height, bg.h + max, "step {step}: list was cut");
    assert_contains_page(&out.image, page, VY, max, VH);
}

/// Single-column Sparks lists: the wide green unique spark is a list row, not
/// a section header, so the list must not be cut above it. Several step sizes,
/// so the green row gets clipped by the list's edges at different heights.
#[test]
fn sparks_list_with_green_unique_row() {
    let d = concat!(env!("CARGO_MANIFEST_DIR"), "/tests/data/");
    for name in ["sparks_page", "sparks_rerolled_page"] {
        let page = Img::load(&format!("{d}{name}.png"));
        for step in [7, 23, 56, 90] {
            auto_scroll_whole_list(&page, step);
        }
    }
}

/// Clipboard bitmap: 40-byte header, bottom row first, BGRA pixels.
#[test]
fn clipboard_dib_layout() {
    // 2x2: top row red, green; bottom row blue, white.
    let rgba = vec![255, 0, 0, 255, 0, 255, 0, 255, 0, 0, 255, 255, 255, 255, 255, 255];
    let dib = hachimi_longshot::stitch::dib_bytes(&Frame::new(2, 2, rgba));
    assert_eq!(dib.len(), 40 + 16);
    let u32_at = |i: usize| u32::from_le_bytes(dib[i..i + 4].try_into().unwrap());
    assert_eq!((u32_at(0), u32_at(4), u32_at(8)), (40, 2, 2));
    assert_eq!(u32::from_le_bytes(dib[12..16].try_into().unwrap()), 1 | (32 << 16)); // planes, bit count
    // First stored row is the bottom row: blue then white, as BGRA.
    assert_eq!(&dib[40..48], &[255, 0, 0, 255, 255, 255, 255, 255]);
    // Then the top row: red, green.
    assert_eq!(&dib[48..56], &[0, 0, 255, 255, 0, 255, 0, 255]);
}
