//! Effective skill points, checked against another tool's number for a real uma.

use hachimi_longshot::skill_sp::{numbers_in, thousands, SkillTable};

/// (id, group_id, rarity, grade_value, need_skill_point) for the skills in
/// the reference screenshot and their chains, as in the game's master.mdb
/// (taken from uma-tools' extract of it).
const ROWS: &[(i32, i32, i32, i32, i32)] = &[
    (100101, 10010, 5, 340, 0),
    (100511, 10051, 5, 340, 0),
    (200151, 20015, 1, 174, 110),
    (200152, 20015, 1, 129, 90),
    (200153, 20015, 1, -129, 50),
    (200154, 20015, 2, 461, 130),
    (200331, 20033, 2, 508, 180),
    (200332, 20033, 1, 217, 180),
    (200333, 20033, 1, -262, 100),
    (200361, 20036, 2, 508, 170),
    (200362, 20036, 1, 217, 170),
    (200461, 20046, 2, 508, 170),
    (200462, 20046, 1, 217, 170),
    (200511, 20051, 2, 508, 170),
    (200512, 20051, 1, 217, 170),
    (200581, 20058, 2, 508, 180),
    (200582, 20058, 1, 217, 180),
    (200961, 20096, 1, 262, 110),
    (200962, 20096, 1, 217, 100),
    (200963, 20096, 2, 508, 150),
    (200971, 20097, 1, 262, 110),
    (200972, 20097, 1, 217, 100),
    (201071, 20107, 2, 334, 120),
    (201072, 20107, 1, 217, 120),
    (201111, 20111, 1, 262, 110),
    (201112, 20111, 1, 217, 100),
    (201113, 20111, 2, 508, 150),
    (201311, 20131, 1, 262, 140),
    (201312, 20131, 1, 217, 130),
    (201321, 20132, 1, 262, 140),
    (201322, 20132, 1, 217, 130),
    (201591, 20159, 1, 217, 160),
    (201592, 20159, 2, 508, 160),
    (201611, 20161, 1, 217, 100),
    (201612, 20161, 2, 508, 180),
    (201901, 20190, 2, 508, 180),
    (201902, 20190, 1, 217, 180),
    (202041, 20204, 2, 508, 160),
    (202042, 20204, 1, 217, 160),
    (202371, 20237, 2, 508, 180),
    (202372, 20237, 1, 217, 180),
    (202551, 20255, 2, 633, 200),
    (202552, 20255, 1, 263, 200),
    (900101, 90010, 1, 180, 200),
    (900511, 90051, 1, 180, 200),
    (104201111, 10420111, 4, 633, 0),
    (104201211, 10420121, 4, 394, 0),
];

/// Evolved skill -> base: The World Is My Oyster from Shocking Flash,
/// Pearlescent Danceoff from Big-Sisterly.
const EVOLUTIONS: &[(i32, i32)] = &[(104201111, 200963), (104201211, 201071)];

/// The skills in the reference screenshot (4,260 effective SP).
const SCREENSHOT: &[i32] = &[
    // I'm Possible! (own unique) is a 1xxxxx id with no cost; any id of that shape works.
    100101, // stands in for the own unique: costs 0
    900101, // Shooting for Victory! (inherited)
    900511, // Budding Blossom (inherited)
    200154, // Firm Course Menace
    200362, // Straightaway Adept
    200461, // It's On!
    200511, // In Body and Mind
    200582, // Prepared to Pass
    104201111, // The World Is My Oyster
    200972, // Sprint Corners ○
    104201211, // Pearlescent Danceoff
    201312, // Pace Chaser Straightaways ○
    201322, // Pace Chaser Corners ○
    201591, // Uma Stan
    201611, // Tail Held High
    201901, // Neck and Neck
    202042, // Light as a Feather
    202371, // Unstoppable
    202551, // Divine Speed
];

fn create_db(path: &std::path::Path) {
    let c = rusqlite::Connection::open(path).unwrap();
    c.execute_batch(
        "CREATE TABLE skill_data (id INTEGER PRIMARY KEY, group_id INTEGER, rarity INTEGER, grade_value INTEGER);
         CREATE TABLE single_mode_skill_need_point (id INTEGER PRIMARY KEY, need_skill_point INTEGER);
         CREATE TABLE skill_upgrade_description (id INTEGER PRIMARY KEY, card_id INTEGER, rank INTEGER, skill_id INTEGER);
         CREATE TABLE available_skill_set (id INTEGER PRIMARY KEY, available_skill_set_id INTEGER, skill_id INTEGER, need_rank INTEGER);",
    )
    .unwrap();
    for &(id, group, rarity, grade, cost) in ROWS {
        c.execute("INSERT INTO skill_data VALUES (?1, ?2, ?3, ?4)", (id, group, rarity, grade)).unwrap();
        if cost > 0 {
            c.execute("INSERT INTO single_mode_skill_need_point VALUES (?1, ?2)", (id, cost)).unwrap();
        }
    }
    // Each evolution through the card's skill set at that rank. A white skill
    // at the same rank must not be picked over the gold one.
    for (n, &(evolved, base)) in EVOLUTIONS.iter().enumerate() {
        let card = 104201 + n as i32;
        c.execute("INSERT INTO skill_upgrade_description VALUES (?1, ?2, 2, ?3)", (n as i32, card, evolved)).unwrap();
        c.execute("INSERT INTO available_skill_set VALUES (?1, ?2, ?3, 2)", (2 * n as i32, card, base)).unwrap();
        c.execute("INSERT INTO available_skill_set VALUES (?1, ?2, 200972, 2)", (2 * n as i32 + 1, card)).unwrap();
    }
}

fn table() -> SkillTable {
    static N: std::sync::atomic::AtomicUsize = std::sync::atomic::AtomicUsize::new(0);
    let n = N.fetch_add(1, std::sync::atomic::Ordering::SeqCst);
    let dir = std::env::temp_dir().join(format!("longshot_sp_{}_{n}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let path = dir.join("master.mdb");
    let _ = std::fs::remove_file(&path);
    create_db(&path);
    SkillTable::load(&path).unwrap()
}

#[test]
fn chains_count_lower_tiers() {
    let t = table();
    assert_eq!(t.effective_cost(200331), Some(360), "Professor of Curvature = Corner Adept ○ + itself");
    assert_eq!(t.effective_cost(200332), Some(180), "Corner Adept ○");
    assert_eq!(t.effective_cost(201113), Some(360), "Refraction Arc = Medium Corners ○ + ◎ + itself");
    assert_eq!(t.effective_cost(201111), Some(210), "Medium Corners ◎ = ○ + ◎");
    assert_eq!(t.effective_cost(200154), Some(330), "Firm Course Menace skips Firm Conditions ×");
}

#[test]
fn uniques_and_evolved_skills() {
    let t = table();
    assert_eq!(t.effective_cost(100101), Some(0), "own unique");
    assert_eq!(t.effective_cost(900101), Some(200), "inherited unique");
    assert_eq!(t.effective_cost(104201111), Some(360), "evolved from Shocking Flash");
    assert_eq!(t.effective_cost(104201211), Some(240), "evolved from Big-Sisterly");
}

#[test]
fn matches_reference_screenshot() {
    let t = table();
    let (total, unknown) = t.total(SCREENSHOT);
    assert_eq!(unknown, 0);
    assert_eq!(total, 4260);
    assert_eq!(thousands(total), "4,260");
}

#[test]
fn one_chain_counts_once() {
    let t = table();
    // A white and its gold listed together only count the gold's chain.
    assert_eq!(t.total(&[200332, 200331]), (360, 0));
    assert_eq!(t.total(&[123]), (0, 1));
}

#[test]
fn thousands_separator() {
    assert_eq!(thousands(0), "0");
    assert_eq!(thousands(999), "999");
    assert_eq!(thousands(1000), "1,000");
    assert_eq!(thousands(1234567), "1,234,567");
}

#[test]
fn numbers_on_screen() {
    let texts: Vec<String> = ["22,402", "1349", "Lvl 3", "Speed", "A+ 981", "1,132 / 1,200", "Sprint F"]
        .iter()
        .map(|s| s.to_string())
        .collect();
    let n = numbers_in(&texts);
    for x in [22402, 1349, 3, 981, 1132, 1200] {
        assert!(n.contains(&x), "{x} missing from {n:?}");
    }
    assert!(!n.contains(&22) && !n.contains(&402));
}
