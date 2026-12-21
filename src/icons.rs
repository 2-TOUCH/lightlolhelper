// Data Dragon icon cache for the summoner spell timer buttons.
// Downloads champion portraits and summoner spell icons once, caches the PNGs
// under %APPDATA%\lightlolhelper\icons and keeps a small RGBA copy in memory.
use std::collections::HashMap;
use std::path::PathBuf;
use std::sync::{Arc, Mutex, OnceLock};

pub const ICON_SIZE: usize = 96;

static CHAMP_IDS: OnceLock<Mutex<HashMap<String, String>>> = OnceLock::new();
static ICONS: OnceLock<Mutex<HashMap<String, Arc<Vec<u8>>>>> = OnceLock::new();
static VERSION: OnceLock<Mutex<String>> = OnceLock::new();
static LAST_WANTED: Mutex<String> = Mutex::new(String::new());

fn app_dir() -> PathBuf {
    let base = std::env::var("APPDATA").unwrap_or_else(|_| ".".to_string());
    PathBuf::from(base).join("lightlolhelper")
}

fn icons_dir() -> PathBuf {
    app_dir().join("icons")
}

fn champ_ids_file() -> PathBuf {
    app_dir().join("champion_ids.json")
}

fn version_file() -> PathBuf {
    app_dir().join("ddragon_version.txt")
}

fn champ_ids() -> &'static Mutex<HashMap<String, String>> {
    CHAMP_IDS.get_or_init(|| Mutex::new(HashMap::new()))
}

fn icons() -> &'static Mutex<HashMap<String, Arc<Vec<u8>>>> {
    ICONS.get_or_init(|| Mutex::new(HashMap::new()))
}

fn ddragon_version(client: &reqwest::blocking::Client) -> String {
    let m = VERSION.get_or_init(|| Mutex::new(String::new()));
    let mut v = m.lock().unwrap();
    if !v.is_empty() {
        return v.clone();
    }
    if let Ok(txt) = std::fs::read_to_string(version_file()) {
        let t = txt.trim().to_string();
        if !t.is_empty() {
            *v = t.clone();
            return t;
        }
    }
    let fetched = client
        .get("https://ddragon.leagueoflegends.com/api/versions.json")
        .send()
        .and_then(|r| r.json::<Vec<String>>())
        .ok()
        .and_then(|a| a.into_iter().next());
    let t = fetched.unwrap_or_else(|| "16.24.1".to_string());
    let _ = std::fs::write(version_file(), &t);
    *v = t.clone();
    t
}

fn load_or_fetch_champ_ids(client: &reqwest::blocking::Client, ver: &str) {
    if !champ_ids().lock().unwrap().is_empty() {
        return;
    }
    let mut map: HashMap<String, String> = HashMap::new();
    if let Ok(txt) = std::fs::read_to_string(champ_ids_file()) {
        if let Ok(m) = serde_json::from_str::<HashMap<String, String>>(&txt) {
            map = m;
        }
    }
    if map.is_empty() {
        if let Ok(body) = client
            .get(format!(
                "https://ddragon.leagueoflegends.com/cdn/{ver}/data/en_US/champion.json"
            ))
            .send()
            .and_then(|r| r.json::<serde_json::Value>())
        {
            if let Some(obj) = body.pointer("/data").and_then(|d| d.as_object()) {
                for (key, c) in obj {
                    if let Some(name) = c.get("name").and_then(|n| n.as_str()) {
                        map.insert(name.to_string(), key.clone());
                    }
                    map.insert(key.clone(), key.clone());
                }
            }
            if !map.is_empty() {
                let _ = std::fs::create_dir_all(app_dir());
                if let Ok(json) = serde_json::to_string(&map) {
                    let _ = std::fs::write(champ_ids_file(), json);
                }
            }
        }
    }
    *champ_ids().lock().unwrap() = map;
}

pub fn spell_icon_id(display: &str) -> Option<&'static str> {
    // Match on substrings: the Live Client API reports upgraded forms such as
    // "Unleashed Teleport" alongside the plain spell names.
    let n = display.to_ascii_lowercase();
    if n.contains("smite") {
        return Some("SummonerSmite");
    }
    if n.contains("teleport") {
        return Some("SummonerTeleport");
    }
    if n.contains("flash") {
        return Some("SummonerFlash");
    }
    if n.contains("ignite") {
        return Some("SummonerDot");
    }
    if n.contains("heal") {
        return Some("SummonerHeal");
    }
    if n.contains("barrier") {
        return Some("SummonerBarrier");
    }
    if n.contains("exhaust") {
        return Some("SummonerExhaust");
    }
    if n.contains("ghost") {
        return Some("SummonerHaste");
    }
    if n.contains("cleanse") {
        return Some("SummonerBoost");
    }
    if n.contains("clarity") {
        return Some("SummonerMana");
    }
    if n.contains("mark") || n.contains("snowball") {
        return Some("SummonerSnowball");
    }
    if n.contains("flee") {
        return Some("SummonerCherryHold");
    }
    if n.contains("to the king") {
        return Some("SummonerPoroRecall");
    }
    if n.contains("poro toss") {
        return Some("SummonerPoroThrow");
    }
    None
}

/// Make sure the champion portraits and spell icons for the current enemy
/// roster are downloaded, cached and loaded into memory. Cheap no-op when the
/// roster has not changed. Safe to call from the poll thread.
pub fn ensure(client: &reqwest::blocking::Client, enemy_spells: &[(String, String, u32)]) {
    let sig: String = enemy_spells
        .iter()
        .map(|(c, s, _)| format!("{c}|{s};"))
        .collect();
    if sig.is_empty() {
        return;
    }
    {
        let mut last = LAST_WANTED.lock().unwrap();
        if *last == sig {
            return;
        }
        *last = sig;
    }
    let ver = ddragon_version(client);
    load_or_fetch_champ_ids(client, &ver);
    let mut want: Vec<(String, String)> = Vec::new();
    {
        let ids = champ_ids().lock().unwrap();
        for (champ, spell, _level) in enemy_spells {
            if let Some(id) = ids.get(champ) {
                want.push((
                    format!("champ:{id}"),
                    format!("https://ddragon.leagueoflegends.com/cdn/{ver}/img/champion/{id}.png"),
                ));
            }
            if let Some(id) = spell_icon_id(spell) {
                want.push((
                    format!("spell:{id}"),
                    format!("https://ddragon.leagueoflegends.com/cdn/{ver}/img/spell/{id}.png"),
                ));
            }
        }
    }
    let dir = icons_dir();
    let _ = std::fs::create_dir_all(&dir);
    for (key, url) in want {
        if icons().lock().unwrap().contains_key(&key) {
            continue;
        }
        let fname = format!("{}.png", key.replace(':', "_"));
        let path = dir.join(&fname);
        let bytes = match std::fs::read(&path) {
            Ok(b) => Some(b),
            Err(_) => match client.get(&url).send().and_then(|r| r.error_for_status()) {
                Ok(resp) => match resp.bytes() {
                    Ok(b) => {
                        let v = b.to_vec();
                        let _ = std::fs::write(&path, &v);
                        Some(v)
                    }
                    Err(_) => None,
                },
                Err(_) => None,
            },
        };
        if let Some(bytes) = bytes {
            if let Ok(img) = image::load_from_memory(&bytes) {
                let small = image::imageops::resize(
                    &img.to_rgba8(),
                    ICON_SIZE as u32,
                    ICON_SIZE as u32,
                    image::imageops::FilterType::Triangle,
                );
                icons()
                    .lock()
                    .unwrap()
                    .insert(key, Arc::new(small.into_raw()));
            }
        }
    }
}

/// 96x96 RGBA champion portrait, when downloaded.
pub fn champ_icon(champion: &str) -> Option<Arc<Vec<u8>>> {
    let id = champ_ids().lock().unwrap().get(champion).cloned()?;
    icons().lock().unwrap().get(&format!("champ:{id}")).cloned()
}

/// 96x96 RGBA summoner spell icon, when downloaded.
pub fn spell_icon(spell: &str) -> Option<Arc<Vec<u8>>> {
    let id = spell_icon_id(spell)?;
    icons().lock().unwrap().get(&format!("spell:{id}")).cloned()
}
