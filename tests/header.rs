//! The effective SP header on real captures of the uma details dialog.

use hachimi_longshot::header::{add_sp_header, find_skills_tab};
use hachimi_longshot::stitch::{encode_png, Collector, Frame};

fn load(name: &str) -> Frame {
    let path = format!("{}/tests/data/{name}", env!("CARGO_MANIFEST_DIR"));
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
    Frame::new(w, h, px)
}

fn save(img: &Frame, var: &str) {
    if let Ok(p) = std::env::var(var) {
        encode_png(img, std::path::Path::new(&p)).unwrap();
    }
}

#[test]
fn finds_selected_skills_tab() {
    let bar = find_skills_tab(&load("details.png")).expect("skills tab");
    assert!((448..=456).contains(&bar.top), "{bar:?}");
    assert!((480..=488).contains(&bar.bottom), "{bar:?}");
    assert!((262..=270).contains(&bar.left), "{bar:?}");
    assert!((830..=850).contains(&bar.right), "{bar:?}");
}

#[test]
fn no_header_without_the_skills_tab() {
    // A plain list (no tabs at all).
    assert!(find_skills_tab(&load("list_page.png")).is_none());
    assert!(find_skills_tab(&load("inspiration_page.png")).is_none());
    // Inspiration selected instead: move the green tab one slot to the right.
    let mut img = load("details.png");
    let bar = find_skills_tab(&img).unwrap();
    let tab = (bar.right - bar.left) / 3;
    for y in bar.top..bar.bottom {
        let row = img.rgba[y * img.width * 4..(y + 1) * img.width * 4].to_vec();
        for x in bar.left..bar.left + tab {
            let (a, b) = ((y * img.width + x) * 4, (y * img.width + x + tab) * 4);
            img.rgba[b..b + 4].copy_from_slice(&row[x * 4..x * 4 + 4]);
            img.rgba[a..a + 4].copy_from_slice(&row[(x + tab) * 4..(x + tab) * 4 + 4]);
        }
    }
    assert!(find_skills_tab(&img).is_none());
    assert!(add_sp_header(&img, "1").is_none());
}

#[test]
fn header_goes_under_the_tabs() {
    let img = load("details.png");
    let out = add_sp_header(&img, "4,260").expect("header added");
    save(&out, "SAVE_HEADER");
    let band = out.height - img.height;
    assert!((30..=45).contains(&band), "band {band}");
    // Everything above the tabs' gap is unchanged, and the list follows the band.
    let stride = img.width * 4;
    assert_eq!(out.rgba[..486 * stride], img.rgba[..486 * stride]);
    assert_eq!(out.rgba[(500 + band) * stride..], img.rgba[500 * stride..]);
    // Some dark text was drawn on the right half of the dialog.
    let dark = (486..486 + band)
        .flat_map(|y| (560..840).map(move |x| (y, x)))
        .filter(|&(y, x)| out.rgba[(y * out.width + x) * 4] < 140)
        .count();
    assert!(dark > 200, "dark pixels {dark}");
}

/// The whole flow: scroll the skill list inside the dialog, stitch, add the header.
#[test]
fn header_on_stitched_skill_list() {
    let bg = load("details.png");
    let page = load("list_page.png");
    let (vx, vy, vh) = (262, 497, 443);
    let mut c = Collector::new(100);
    let mut scroll = 0;
    let max_scroll = page.height - vh;
    loop {
        let mut px = bg.rgba.clone();
        for y in 0..vh {
            let src = &page.rgba[(scroll + y) * page.width * 4..(scroll + y + 1) * page.width * 4];
            let d = ((vy + y) * bg.width + vx) * 4;
            px[d..d + page.width * 4].copy_from_slice(src);
        }
        c.push(Frame::new(bg.width, bg.height, px));
        if scroll == max_scroll {
            break;
        }
        scroll = (scroll + 56).min(max_scroll);
    }
    let stitched = c.finish(100_000).unwrap();
    assert!(stitched.scrolled);
    let out = add_sp_header(&stitched.image, "4,260").expect("header on stitched image");
    save(&out, "SAVE_HEADER_STITCHED");
    assert!(out.height > stitched.image.height);
}
