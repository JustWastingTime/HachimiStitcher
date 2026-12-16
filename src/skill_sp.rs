//! Effective skill points: what an uma's skills would cost to learn at full
//! price, counting the lower tiers a skill builds on.
//!
//! Costs come from the game's own `master.mdb` (a plain SQLite file in the
//! game's data folder), opened read-only:
//!
//! - `skill_data`: `group_id` ties an upgrade chain together (Corner Adept ○
//!   and Professor of Curvature share one), `rarity` orders it (1 white,
//!   2 gold) and a negative `grade_value` marks the × version.
//! - `single_mode_skill_need_point`: the base SP cost of each skill.
//! - `skill_upgrade_speciality` and `skill_upgrade_description` +
//!   `available_skill_set`: which gold skill an evolved (pink) skill came from.
//!
//! A skill's effective cost is the sum of its chain up to and including it,
//! ordered ○ → ◎ → gold (× left out). Refraction Arc = Medium Corners ○ +
//! Medium Corners ◎ + Refraction Arc. An evolved skill costs what the skill it
//! evolved from costs. The uma's own unique costs nothing; inherited uniques
//! have their own cost. Hint discounts are not applied.

use std::collections::HashMap;
use std::path::Path;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct SkillRow {
    pub id: i32,
    pub group_id: i32,
    pub rarity: i32,
    pub grade_value: i32,
    pub need_point: i32,
}

#[derive(Default)]
pub struct SkillTable {
    skills: HashMap<i32, SkillRow>,
    /// Chains: group id -> member ids in buying order (○, ◎, gold), × left out.
    chains: HashMap<i32, Vec<i32>>,
    /// Evolved skill id -> the skill it evolved from.
    evolved_from: HashMap<i32, i32>,
}

impl SkillTable {
    /// Build from rows of `skill_data` (with costs) and evolved -> base pairs.
    pub fn new(rows: impl IntoIterator<Item = SkillRow>, evolutions: impl IntoIterator<Item = (i32, i32)>) -> Self {
        let skills: HashMap<i32, SkillRow> = rows.into_iter().map(|r| (r.id, r)).collect();
        let mut evolved_from = HashMap::new();
        for (evolved, base) in evolutions {
            // Several candidates can exist for one evolved skill; keep the
            // costliest, which is the gold skill rather than a white one.
            let cost = |id: &i32| skills.get(id).map_or(-1, |s| s.need_point);
            let better = evolved_from.get(&evolved).map_or(true, |old| cost(&base) > cost(old));
            if evolved != base && skills.contains_key(&base) && better {
                evolved_from.insert(evolved, base);
            }
        }
        let mut chains: HashMap<i32, Vec<i32>> = HashMap::new();
        for s in skills.values() {
            if s.grade_value >= 0 && s.need_point > 0 && !evolved_from.contains_key(&s.id) {
                chains.entry(s.group_id).or_default().push(s.id);
            }
        }
        for ids in chains.values_mut() {
            // ○ has a higher id than ◎ within the same rarity.
            ids.sort_by_key(|id| (skills[id].rarity, -id));
        }
        Self { skills, chains, evolved_from }
    }

    /// Read the tables from the game's `master.mdb`.
    pub fn load(master_mdb: &Path) -> Result<Self, String> {
        use rusqlite::{Connection, OpenFlags};
        let conn = Connection::open_with_flags(
            master_mdb,
            OpenFlags::SQLITE_OPEN_READ_ONLY | OpenFlags::SQLITE_OPEN_NO_MUTEX,
        )
        .map_err(|e| format!("open {}: {e}", master_mdb.display()))?;
        let mut stmt = conn
            .prepare(
                "SELECT s.id, s.group_id, s.rarity, s.grade_value, COALESCE(sp.need_skill_point, 0)
                   FROM skill_data s
              LEFT JOIN single_mode_skill_need_point sp ON sp.id = s.id",
            )
            .map_err(|e| format!("read skill_data: {e}"))?;
        let rows: Vec<SkillRow> = stmt
            .query_map([], |r| {
                Ok(SkillRow {
                    id: r.get(0)?,
                    group_id: r.get(1)?,
                    rarity: r.get(2)?,
                    grade_value: r.get(3)?,
                    need_point: r.get(4)?,
                })
            })
            .and_then(|it| it.collect())
            .map_err(|e| format!("read skill_data: {e}"))?;
        // Evolution tables differ between game versions; a missing one just
        // means fewer evolved skills are recognised.
        let pairs = |sql: &str| -> Vec<(i32, i32)> {
            conn.prepare(sql)
                .and_then(|mut st| st.query_map([], |r| Ok((r.get(0)?, r.get(1)?)))?.collect())
                .unwrap_or_default()
        };
        let mut evolutions = pairs("SELECT skill_id, base_skill_id FROM skill_upgrade_speciality");
        evolutions.extend(pairs(
            "SELECT p.skill_id, a.skill_id
               FROM skill_upgrade_description p
               JOIN available_skill_set a ON a.available_skill_set_id = p.card_id AND a.need_rank = p.rank",
        ));
        Ok(Self::new(rows, evolutions))
    }

    pub fn len(&self) -> usize {
        self.skills.len()
    }

    pub fn is_empty(&self) -> bool {
        self.skills.is_empty()
    }

    /// (group, position in its chain, effective cost) of one skill.
    fn chain_cost(&self, id: i32) -> Option<(i32, usize, u32)> {
        let id = self.evolved_from.get(&id).copied().unwrap_or(id);
        let s = self.skills.get(&id)?;
        let Some(chain) = self.chains.get(&s.group_id).filter(|c| c.contains(&id)) else {
            // Uniques and the like: cost on its own (0 for the uma's own unique).
            return Some((s.group_id, 0, s.need_point.max(0) as u32));
        };
        let pos = chain.iter().position(|&c| c == id)?;
        let cost = chain[..=pos].iter().map(|c| self.skills[c].need_point.max(0) as u32).sum();
        Some((s.group_id, pos, cost))
    }

    /// Effective cost of one skill (`None` if the skill isn't in the table).
    pub fn effective_cost(&self, id: i32) -> Option<u32> {
        self.chain_cost(id).map(|(_, _, c)| c)
    }

    /// Effective skill points of a whole skill list, and how many skills
    /// weren't found in the table.
    pub fn total(&self, skill_ids: &[i32]) -> (u32, usize) {
        let mut by_group: HashMap<i32, (usize, u32)> = HashMap::new();
        let mut unknown = 0;
        let mut loose = 0;
        for &id in skill_ids {
            match self.chain_cost(id) {
                Some((group, pos, cost)) if self.chains.contains_key(&group) => {
                    // Two skills of one chain: only the higher one counts.
                    let e = by_group.entry(group).or_insert((pos, cost));
                    if pos > e.0 {
                        *e = (pos, cost);
                    }
                }
                Some((_, _, cost)) => loose += cost,
                None => unknown += 1,
            }
        }
        (loose + by_group.values().map(|&(_, c)| c).sum::<u32>(), unknown)
    }
}

/// Every number shown in the texts, with thousands separators removed.
pub fn numbers_in(texts: &[String]) -> std::collections::HashSet<i64> {
    let mut out = std::collections::HashSet::new();
    for t in texts {
        let mut cur = String::new();
        let chars: Vec<char> = t.chars().collect();
        for (i, &c) in chars.iter().enumerate() {
            let sep = c == ',' && !cur.is_empty() && chars.get(i + 1).is_some_and(|n| n.is_ascii_digit());
            if c.is_ascii_digit() {
                cur.push(c);
            } else if !sep {
                if let Ok(n) = cur.parse() {
                    out.insert(n);
                }
                cur.clear();
            }
        }
        if let Ok(n) = cur.parse() {
            out.insert(n);
        }
    }
    out
}

/// 4260 -> "4,260".
pub fn thousands(n: u32) -> String {
    let s = n.to_string();
    let mut out = String::new();
    for (i, c) in s.chars().enumerate() {
        if i > 0 && (s.len() - i) % 3 == 0 {
            out.push(',');
        }
        out.push(c);
    }
    out
}
