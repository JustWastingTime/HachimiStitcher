//! Read-only lookup of the uma shown on screen, through Hachimi's il2cpp API.
//!
//! Used only for the effective skill points header. Everything here runs on
//! the game's main thread (scheduled through Hachimi) and only *reads*:
//!
//! 1. `UnityEngine.Object.FindObjectsOfType(MonoBehaviour)` lists the active
//!    UI components (Hachimi itself uses the same engine call).
//! 2. Their fields are checked, by type, for a
//!    `Gallop.WorkTrainedCharaData.TrainedCharaData`: the veteran an open
//!    screen is showing. One level of nesting is followed too.
//! 3. If no screen holds one that way, the numbers shown on screen (texts of
//!    the same components) are matched against every veteran on the account
//!    (`WorkDataManager.trainedCharaData.dataDic`): the one whose five stats
//!    and rank score are all on screen.
//! 4. That veteran's `acquiredSkillArray` gives the skill ids.
//!
//! No hooks are installed and nothing is written. Field values are copied out
//! with `il2cpp_field_get_value`; the only game method called is
//! `WorkDataManager`'s `Instance` getter, through Hachimi.

use std::collections::HashMap;
use std::ffi::{c_char, c_void, CStr, CString};
use std::panic::{catch_unwind, AssertUnwindSafe};
use std::path::PathBuf;
use std::sync::{Mutex, OnceLock};
use std::time::{Duration, Instant};

type GetApiFn = extern "C" fn(name: *const c_char) -> *mut c_void;
type Ptr = *mut c_void;

/// Hachimi's plugin API calls used here.
struct Hachimi {
    resolve_symbol: unsafe extern "C" fn(*const c_char) -> Ptr,
    get_assembly_image: unsafe extern "C" fn(*const c_char) -> Ptr,
    get_class: unsafe extern "C" fn(Ptr, *const c_char, *const c_char) -> Ptr,
    find_nested_class: unsafe extern "C" fn(Ptr, *const c_char) -> Ptr,
    get_field_from_name: unsafe extern "C" fn(Ptr, *const c_char) -> Ptr,
    get_field_value: unsafe extern "C" fn(Ptr, Ptr, *mut c_void),
    resolve_icall: unsafe extern "C" fn(*const c_char) -> Ptr,
    get_main_thread: unsafe extern "C" fn() -> Ptr,
    schedule_on_thread: unsafe extern "C" fn(Ptr, unsafe extern "C" fn()),
    get_data_path: unsafe extern "C" fn() -> *const c_char,
    get_singleton: unsafe extern "C" fn(Ptr) -> Ptr,
}

/// il2cpp exports from the game, resolved through Hachimi.
struct Il2cpp {
    class_get_fields: unsafe extern "C" fn(Ptr, *mut Ptr) -> Ptr,
    field_get_flags: unsafe extern "C" fn(Ptr) -> i32,
    field_get_type: unsafe extern "C" fn(Ptr) -> Ptr,
    field_get_name: unsafe extern "C" fn(Ptr) -> *const c_char,
    class_from_type: unsafe extern "C" fn(Ptr) -> Ptr,
    class_get_parent: unsafe extern "C" fn(Ptr) -> Ptr,
    class_get_name: unsafe extern "C" fn(Ptr) -> *const c_char,
    class_get_namespace: unsafe extern "C" fn(Ptr) -> *const c_char,
    class_is_valuetype: unsafe extern "C" fn(Ptr) -> bool,
    class_get_type: unsafe extern "C" fn(Ptr) -> Ptr,
    type_get_object: unsafe extern "C" fn(Ptr) -> Ptr,
    class_get_element_class: unsafe extern "C" fn(Ptr) -> Ptr,
    class_value_size: unsafe extern "C" fn(Ptr, *mut u32) -> i32,
    field_get_offset: unsafe extern "C" fn(Ptr) -> i32,
}

static HACHIMI: OnceLock<Hachimi> = OnceLock::new();

/// Load the API pointers. False if this Hachimi build lacks any of them, in
/// which case the header is simply never added.
pub fn init(get_api: GetApiFn) -> bool {
    unsafe fn load<T>(get_api: GetApiFn, name: &CStr) -> Option<T> {
        let p = get_api(name.as_ptr());
        (!p.is_null()).then(|| std::mem::transmute_copy(&p))
    }
    let h = unsafe {
        (|| {
            Some(Hachimi {
                resolve_symbol: load(get_api, c"il2cpp_resolve_symbol")?,
                get_assembly_image: load(get_api, c"il2cpp_get_assembly_image")?,
                get_class: load(get_api, c"il2cpp_get_class")?,
                find_nested_class: load(get_api, c"il2cpp_find_nested_class")?,
                get_field_from_name: load(get_api, c"il2cpp_get_field_from_name")?,
                get_field_value: load(get_api, c"il2cpp_get_field_value")?,
                resolve_icall: load(get_api, c"il2cpp_resolve_icall")?,
                get_main_thread: load(get_api, c"il2cpp_get_main_thread")?,
                schedule_on_thread: load(get_api, c"il2cpp_schedule_on_thread")?,
                get_data_path: load(get_api, c"hachimi_get_data_path")?,
                get_singleton: load(get_api, c"il2cpp_get_singleton_like_instance")?,
            })
        })()
    };
    match h {
        Some(h) => HACHIMI.set(h).is_ok(),
        None => false,
    }
}

static IL2CPP: OnceLock<Option<Il2cpp>> = OnceLock::new();

fn il2cpp() -> Option<&'static Il2cpp> {
    IL2CPP
        .get_or_init(|| unsafe {
            let h = HACHIMI.get()?;
            let sym = |name: &CStr| -> Option<Ptr> {
                let p = (h.resolve_symbol)(name.as_ptr());
                (!p.is_null()).then_some(p)
            };
            Some(Il2cpp {
                class_get_fields: std::mem::transmute(sym(c"il2cpp_class_get_fields")?),
                field_get_flags: std::mem::transmute(sym(c"il2cpp_field_get_flags")?),
                field_get_type: std::mem::transmute(sym(c"il2cpp_field_get_type")?),
                field_get_name: std::mem::transmute(sym(c"il2cpp_field_get_name")?),
                class_from_type: std::mem::transmute(
                    sym(c"il2cpp_class_from_il2cpp_type").or_else(|| sym(c"il2cpp_class_from_type"))?,
                ),
                class_get_parent: std::mem::transmute(sym(c"il2cpp_class_get_parent")?),
                class_get_name: std::mem::transmute(sym(c"il2cpp_class_get_name")?),
                class_get_namespace: std::mem::transmute(sym(c"il2cpp_class_get_namespace")?),
                class_is_valuetype: std::mem::transmute(sym(c"il2cpp_class_is_valuetype")?),
                class_get_type: std::mem::transmute(sym(c"il2cpp_class_get_type")?),
                type_get_object: std::mem::transmute(sym(c"il2cpp_type_get_object")?),
                class_get_element_class: std::mem::transmute(sym(c"il2cpp_class_get_element_class")?),
                class_value_size: std::mem::transmute(sym(c"il2cpp_class_value_size")?),
                field_get_offset: std::mem::transmute(sym(c"il2cpp_field_get_offset")?),
            })
        })
        .as_ref()
}

/// What the main thread found.
#[derive(Clone, Debug)]
pub struct Viewed {
    pub skill_ids: Vec<i32>,
    /// Where the veteran was found, for the log.
    pub source: String,
    pub master_mdb: PathBuf,
}

struct Job {
    requested: Instant,
    result: Option<Result<Viewed, String>>,
}

static JOB: Mutex<Option<Job>> = Mutex::new(None);

/// Ask the main thread to look up the uma on screen. Call while the screen
/// is open; collect the answer later with [`wait_result`].
pub fn request() {
    let Some(h) = HACHIMI.get() else { return };
    *JOB.lock().unwrap() = Some(Job { requested: Instant::now(), result: None });
    unsafe {
        let thread = (h.get_main_thread)();
        if thread.is_null() {
            finish(Err("the game's main thread isn't available".into()));
            return;
        }
        (h.schedule_on_thread)(thread, on_main_thread);
    }
}

/// The answer to the last [`request`], waiting up to `timeout` for it.
pub fn wait_result(timeout: Duration) -> Result<Viewed, String> {
    let deadline = Instant::now() + timeout;
    loop {
        {
            let job = JOB.lock().unwrap();
            match &*job {
                None => return Err("no lookup was requested".into()),
                Some(Job { result: Some(r), .. }) => return r.clone(),
                Some(Job { requested, .. }) if Instant::now() >= deadline => {
                    return Err(format!(
                        "the game didn't answer in time ({} ms)",
                        requested.elapsed().as_millis()
                    ));
                }
                _ => {}
            }
        }
        std::thread::sleep(Duration::from_millis(20));
    }
}

fn finish(result: Result<Viewed, String>) {
    if let Some(job) = JOB.lock().unwrap().as_mut() {
        job.result = Some(result);
    }
}

unsafe extern "C" fn on_main_thread() {
    let result = catch_unwind(AssertUnwindSafe(|| lookup()))
        .unwrap_or_else(|_| Err("reading the game's data failed".into()));
    finish(result);
}

// ---------------------------------------------------------------- reading

fn cstr(p: *const c_char) -> String {
    if p.is_null() {
        return String::new();
    }
    unsafe { CStr::from_ptr(p) }.to_string_lossy().into_owned()
}

unsafe fn class_of(obj: Ptr) -> Ptr {
    // Il2CppObject starts with its class pointer.
    *(obj as *const Ptr)
}

unsafe fn class_name(il: &Il2cpp, klass: Ptr) -> String {
    let ns = cstr((il.class_get_namespace)(klass));
    let name = cstr((il.class_get_name)(klass));
    if ns.is_empty() {
        name
    } else {
        format!("{ns}.{name}")
    }
}

/// A non-static field holding an object reference.
#[derive(Clone)]
struct RefField {
    field: Ptr,
    class: Ptr,
    name: String,
}

const FIELD_ATTRIBUTE_STATIC: i32 = 0x10;

struct Walker<'a> {
    il: &'a Il2cpp,
    h: &'a Hachimi,
    target: Ptr,
    fields: HashMap<usize, Vec<RefField>>,
}

impl Walker<'_> {
    /// Reference-typed instance fields of a class and its parents (cached).
    unsafe fn ref_fields(&mut self, klass: Ptr) -> &[RefField] {
        let il = self.il;
        self.fields.entry(klass as usize).or_insert_with(|| {
            let mut out = Vec::new();
            let mut k = klass;
            let mut depth = 0;
            while !k.is_null() && depth < 16 {
                let mut iter: Ptr = std::ptr::null_mut();
                loop {
                    let f = (il.class_get_fields)(k, &mut iter);
                    if f.is_null() {
                        break;
                    }
                    if (il.field_get_flags)(f) & FIELD_ATTRIBUTE_STATIC != 0 {
                        continue;
                    }
                    let ty = (il.field_get_type)(f);
                    if ty.is_null() {
                        continue;
                    }
                    let fc = (il.class_from_type)(ty);
                    if fc.is_null() || (il.class_is_valuetype)(fc) {
                        continue;
                    }
                    out.push(RefField { field: f, class: fc, name: cstr((il.field_get_name)(f)) });
                }
                k = (il.class_get_parent)(k);
                depth += 1;
            }
            out
        })
    }

    unsafe fn read_ref(&self, obj: Ptr, field: Ptr) -> Ptr {
        let mut buf = [0u8; 64];
        (self.h.get_field_value)(obj, field, buf.as_mut_ptr().cast());
        buf.as_ptr().cast::<Ptr>().read_unaligned()
    }

    /// Veterans referenced by `obj` directly, or one object further when `nested`.
    /// Also collects the component's displayed text (`m_Text` / `m_text`).
    unsafe fn find_in(&mut self, obj: Ptr, nested: bool, out: &mut Vec<(Ptr, String)>, texts: &mut Vec<String>) {
        let klass = class_of(obj);
        let owner = class_name(self.il, klass);
        let fields = self.ref_fields(klass).to_vec();
        for f in fields {
            if !nested && (f.name == "m_Text" || f.name == "m_text") {
                if let Some(t) = read_string(self.read_ref(obj, f.field)) {
                    texts.push(t);
                }
            } else if f.class == self.target {
                let v = self.read_ref(obj, f.field);
                if !v.is_null() {
                    out.push((v, format!("{owner}.{}", f.name)));
                }
            } else if nested && cstr((self.il.class_get_namespace)(f.class)) == "Gallop" {
                let inner = self.read_ref(obj, f.field);
                if inner.is_null() {
                    continue;
                }
                let inner_fields = self.ref_fields(class_of(inner)).to_vec();
                for g in inner_fields.iter().filter(|g| g.class == self.target) {
                    let v = self.read_ref(inner, g.field);
                    if !v.is_null() {
                        out.push((v, format!("{owner}.{}.{}", f.name, g.name)));
                    }
                }
            }
        }
    }
}

/// Field-name spellings il2cpp builds use: `x`, `_x`, `<X>k__BackingField`, `X`.
fn name_variants(name: &str) -> Vec<CString> {
    let base = name.trim_start_matches('_');
    let mut cap = base.to_string();
    if let Some(first) = cap.get(0..1) {
        cap.replace_range(0..1, &first.to_uppercase());
    }
    [name.to_string(), format!("_{base}"), format!("<{cap}>k__BackingField"), cap]
        .into_iter()
        .filter_map(|s| CString::new(s).ok())
        .collect()
}

unsafe fn field(h: &Hachimi, obj: Ptr, name: &str) -> Option<Ptr> {
    let klass = class_of(obj);
    name_variants(name).iter().find_map(|n| {
        let f = (h.get_field_from_name)(klass, n.as_ptr());
        (!f.is_null()).then_some(f)
    })
}

/// A CodeStage `ObscuredInt` field: `currentCryptoKey` then `hiddenValue`.
unsafe fn read_obscured_int(h: &Hachimi, obj: Ptr, name: &str) -> Option<i32> {
    let f = field(h, obj, name)?;
    let mut buf = [0u8; 128];
    (h.get_field_value)(obj, f, buf.as_mut_ptr().cast());
    let key = i32::from_le_bytes(buf[0..4].try_into().unwrap());
    let hidden = i32::from_le_bytes(buf[4..8].try_into().unwrap());
    Some(hidden ^ key)
}

/// A managed `System.String` (64-bit layout: length at 0x10, UTF-16 at 0x14).
unsafe fn read_string(s: Ptr) -> Option<String> {
    if s.is_null() {
        return None;
    }
    let len = *(s.byte_add(0x10) as *const i32);
    if !(1..=4096).contains(&len) {
        return None;
    }
    let chars = std::slice::from_raw_parts(s.byte_add(0x14) as *const u16, len as usize);
    Some(String::from_utf16_lossy(chars))
}

/// Values of a `Dictionary<int, T>` with a reference-typed `T`.
unsafe fn dict_values(h: &Hachimi, il: &Il2cpp, dict: Ptr) -> Vec<Ptr> {
    let read_ref = |obj: Ptr, name: &str| -> Ptr {
        let Some(f) = field(h, obj, name) else { return std::ptr::null_mut() };
        let mut buf = [0u8; 64];
        (h.get_field_value)(obj, f, buf.as_mut_ptr().cast());
        buf.as_ptr().cast::<Ptr>().read_unaligned()
    };
    let entries = ["entries", "_entries"].iter().map(|n| read_ref(dict, n)).find(|p| !p.is_null());
    let Some(entries) = entries else { return Vec::new() };
    let count = ["count", "_count"]
        .iter()
        .find_map(|n| {
            let f = field(h, dict, n)?;
            let mut v = 0i32;
            (h.get_field_value)(dict, f, (&raw mut v).cast());
            Some(v)
        })
        .unwrap_or(0);
    let element = (il.class_get_element_class)(class_of(entries));
    if element.is_null() {
        return Vec::new();
    }
    let mut align = 0u32;
    let stride = (il.class_value_size)(element, &mut align);
    let offset = |name: &CStr| {
        let f = (h.get_field_from_name)(element, name.as_ptr());
        if f.is_null() {
            return None;
        }
        // Offsets are reported from the start of a boxed object (16-byte header).
        usize::try_from((il.field_get_offset)(f) - 0x10).ok()
    };
    let (Ok(stride), Some(hash_at), Some(value_at)) = (usize::try_from(stride), offset(c"hashCode"), offset(c"value"))
    else {
        return Vec::new();
    };
    if stride < 16 || value_at + 8 > stride {
        return Vec::new();
    }
    let capacity = *(entries.byte_add(0x18) as *const usize);
    let used = usize::try_from(count).unwrap_or(0).min(capacity).min(10_000);
    let base = entries.byte_add(0x20) as *const u8;
    (0..used)
        .filter_map(|i| {
            let slot = base.add(i * stride);
            let hash = *(slot.add(hash_at) as *const i32);
            let value = *(slot.add(value_at) as *const Ptr);
            (hash >= 0 && !value.is_null()).then_some(value)
        })
        .collect()
}

/// Pick the veteran whose stats and rank score are all on screen, among
/// `candidates` (veterans found on screen components) and the account's
/// veteran list.
unsafe fn match_on_screen(h: &Hachimi, il: &Il2cpp, texts: &[String], candidates: &[Ptr]) -> Result<Ptr, String> {
    let shown = crate::skill_sp::numbers_in(texts);
    let gallop = (h.get_assembly_image)(c"umamusume.dll".as_ptr());
    let wdm_class = (h.get_class)(gallop, c"Gallop".as_ptr(), c"WorkDataManager".as_ptr());
    if wdm_class.is_null() {
        return Err("the game's data manager wasn't found".into());
    }
    let wdm = (h.get_singleton)(wdm_class);
    if wdm.is_null() {
        return Err("the game's data manager isn't loaded".into());
    }
    let read_ref = |obj: Ptr, name: &str| -> Ptr {
        let Some(f) = field(h, obj, name) else { return std::ptr::null_mut() };
        let mut buf = [0u8; 64];
        (h.get_field_value)(obj, f, buf.as_mut_ptr().cast());
        buf.as_ptr().cast::<Ptr>().read_unaligned()
    };
    let work = read_ref(wdm, "trainedCharaData");
    if work.is_null() {
        return Err("the veteran list isn't loaded".into());
    }
    let mut vets = dict_values(h, il, read_ref(work, "dataDic"));
    vets.extend_from_slice(candidates);
    vets.sort();
    vets.dedup();
    let stat = |v: Ptr, name: &str| read_obscured_int(h, v, name).map(i64::from);
    let matches: Vec<Ptr> = vets
        .iter()
        .copied()
        .filter(|&v| {
            ["speed", "stamina", "power", "guts", "wiz", "rankScore"]
                .iter()
                .all(|n| stat(v, n).is_some_and(|x| x > 0 && shown.contains(&x)))
        })
        .collect();
    match matches.as_slice() {
        [one] => Ok(*one),
        [] => {
            let mut sample: Vec<i64> = shown.iter().copied().filter(|&n| n >= 100).collect();
            sample.sort_unstable();
            sample.truncate(40);
            crate::plugin::log(&format!("Numbers on screen: {sample:?}"));
            Err(format!(
                "none of {} veterans matches the stats on screen ({} texts read)",
                vets.len(),
                texts.len()
            ))
        }
        _ => Err(format!("{} veterans match the stats on screen", matches.len())),
    }
}

/// Elements of a reference-typed managed array (64-bit layout).
/// Arrays longer than `max` are treated as unreadable and give nothing.
unsafe fn array_items(array: Ptr, max: usize) -> Vec<Ptr> {
    if array.is_null() {
        return Vec::new();
    }
    let len = *(array.byte_add(0x18) as *const usize);
    if len > max {
        crate::plugin::log(&format!("Skipped an array of {len} items (limit {max})"));
        return Vec::new();
    }
    let base = array.byte_add(0x20) as *const Ptr;
    (0..len).map(|i| *base.add(i)).filter(|p| !p.is_null()).collect()
}

fn lookup() -> Result<Viewed, String> {
    let h = HACHIMI.get().ok_or("plugin API missing")?;
    let il = il2cpp().ok_or("this Hachimi build lacks some il2cpp functions")?;
    unsafe {
        let master_mdb = {
            let p = (h.get_data_path)();
            PathBuf::from(cstr(p)).join("master").join("master.mdb")
        };

        let gallop = (h.get_assembly_image)(c"umamusume.dll".as_ptr());
        let core = (h.get_assembly_image)(c"UnityEngine.CoreModule.dll".as_ptr());
        if gallop.is_null() || core.is_null() {
            return Err("game assemblies not found".into());
        }
        let work = (h.get_class)(gallop, c"Gallop".as_ptr(), c"WorkTrainedCharaData".as_ptr());
        let target = if work.is_null() {
            std::ptr::null_mut()
        } else {
            (h.find_nested_class)(work, c"TrainedCharaData".as_ptr())
        };
        if target.is_null() {
            return Err("the game's veteran data class wasn't found".into());
        }
        let mono = (h.get_class)(core, c"UnityEngine".as_ptr(), c"MonoBehaviour".as_ptr());
        let find = (h.resolve_icall)(c"UnityEngine.Object::FindObjectsOfType(System.Type,System.Boolean)".as_ptr());
        if mono.is_null() || find.is_null() {
            return Err("Unity's object search isn't available".into());
        }
        let find: unsafe extern "C" fn(Ptr, bool) -> Ptr = std::mem::transmute(find);
        let type_obj = (il.type_get_object)((il.class_get_type)(mono));
        // A busy screen has thousands of active components.
        let objects = array_items(find(type_obj, false), 200_000);

        let mut w = Walker { il, h, target, fields: HashMap::new() };
        let mut found = Vec::new();
        let mut texts = Vec::new();
        for &o in &objects {
            w.find_in(o, false, &mut found, &mut texts);
        }
        if found.is_empty() {
            let mut none = Vec::new();
            for &o in &objects {
                w.find_in(o, true, &mut found, &mut none);
            }
        }
        let (tcd, source) = match pick(&found) {
            Ok(tcd) => {
                let source = found.iter().find(|(p, _)| *p == tcd).map(|(_, s)| s.clone()).unwrap_or_default();
                (tcd, source)
            }
            // Nothing held directly, or several (a veteran list behind the
            // dialog holds one per button): use the numbers on screen.
            Err(e) => {
                if found.is_empty() {
                    log_screen_classes(il, &objects);
                }
                let candidates: Vec<Ptr> = found.iter().map(|(p, _)| *p).collect();
                let tcd = match_on_screen(h, il, &texts, &candidates).map_err(|e2| format!("{e}; {e2}"))?;
                (tcd, "matched by the stats on screen".to_string())
            }
        };

        let skills = field(h, tcd, "acquiredSkillArray").ok_or("the veteran has no skill list")?;
        let mut buf = [0u8; 64];
        (h.get_field_value)(tcd, skills, buf.as_mut_ptr().cast());
        let arr = buf.as_ptr().cast::<Ptr>().read_unaligned();
        let skill_ids: Vec<i32> = array_items(arr, 1000)
            .into_iter()
            .filter_map(|s| read_obscured_int(h, s, "masterId"))
            .filter(|&id| id > 0)
            .collect();
        if skill_ids.is_empty() {
            return Err("the veteran's skill list was empty".into());
        }
        Ok(Viewed { skill_ids, source, master_mdb })
    }
}

/// For finding the details screen's class later: log the active components
/// whose class name looks related.
unsafe fn log_screen_classes(il: &Il2cpp, objects: &[Ptr]) {
    let mut names: Vec<String> = objects
        .iter()
        .map(|&o| class_name(il, class_of(o)))
        .filter(|n| {
            let l = n.to_lowercase();
            ["detail", "trained", "chara", "skill"].iter().any(|k| l.contains(k))
        })
        .collect();
    names.sort();
    names.dedup();
    names.truncate(60);
    crate::plugin::log(&format!("Screen components ({} active): {}", objects.len(), names.join(", ")));
}

/// Choose the veteran the screen shows among everything found.
fn pick(found: &[(Ptr, String)]) -> Result<Ptr, String> {
    let distinct = |items: &[&(Ptr, String)]| -> Vec<Ptr> {
        let mut v: Vec<Ptr> = items.iter().map(|(p, _)| *p).collect();
        v.sort();
        v.dedup();
        v
    };
    let all: Vec<&(Ptr, String)> = found.iter().collect();
    let d = distinct(&all);
    if d.len() == 1 {
        return Ok(d[0]);
    }
    if d.is_empty() {
        return Err("no uma details screen is open".into());
    }
    // A list behind the dialog can hold many veterans; the dialog says "Detail".
    let detail: Vec<&(Ptr, String)> = found.iter().filter(|(_, s)| s.to_lowercase().contains("detail")).collect();
    let dd = distinct(&detail);
    if dd.len() == 1 {
        return Ok(dd[0]);
    }
    let mut names: Vec<&str> = found.iter().map(|(_, s)| s.as_str()).collect();
    names.sort_unstable();
    names.dedup();
    names.truncate(8);
    Err(format!("{} umas are on screen ({})", d.len(), names.join(", ")))
}
