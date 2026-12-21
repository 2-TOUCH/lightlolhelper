// Data layer: reads Riot's official Live Client Data API served by the running
// game on https://127.0.0.1:2999. No memory reading, no injection.
use std::collections::HashMap;
use std::sync::OnceLock;
use std::time::Duration;

use serde::Deserialize;

/// Item id -> gold cost (Data Dragon item.json), cached on disk.
static ITEM_COSTS: OnceLock<HashMap<u32, u64>> = OnceLock::new();

fn item_cache_path() -> std::path::PathBuf {
    let base = std::env::var("APPDATA").unwrap_or_else(|_| ".".to_string());
    std::path::PathBuf::from(base).join("lightlolhelper").join("item_costs.json")
}

/// Load item costs from the local cache, or download them once from Data
/// Dragon. Safe to call repeatedly; failures leave the map empty.
pub fn init_item_costs(client: &reqwest::blocking::Client) {
    if ITEM_COSTS.get().is_some() {
        return;
    }
    let mut map: HashMap<u32, u64> = HashMap::new();
    if let Ok(txt) = std::fs::read_to_string(item_cache_path()) {
        if let Ok(m) = serde_json::from_str::<HashMap<String, u64>>(&txt) {
            for (k, v) in m {
                if let Ok(id) = k.parse::<u32>() {
                    map.insert(id, v);
                }
            }
        }
    }
    if map.is_empty() {
        let version = client
            .get("https://ddragon.leagueoflegends.com/api/versions.json")
            .send()
            .and_then(|r| r.json::<Vec<String>>())
            .ok()
            .and_then(|v| v.into_iter().next());
        if let Some(version) = version {
            if let Ok(body) = client
                .get(format!(
                    "https://ddragon.leagueoflegends.com/cdn/{version}/data/en_US/item.json"
                ))
                .send()
                .and_then(|r| r.json::<serde_json::Value>())
            {
                if let Some(obj) = body.pointer("/data").and_then(|d| d.as_object()) {
                    for (k, item) in obj {
                        if let (Ok(id), Some(total)) = (
                            k.parse::<u32>(),
                            item.pointer("/gold/total").and_then(|g| g.as_u64()),
                        ) {
                            map.insert(id, total);
                        }
                    }
                }
            }
        }
        if !map.is_empty() {
            let ser: HashMap<String, u64> =
                map.iter().map(|(k, v)| (k.to_string(), *v)).collect();
            if let Some(dir) = item_cache_path().parent() {
                let _ = std::fs::create_dir_all(dir);
            }
            if let Ok(json) = serde_json::to_string(&ser) {
                let _ = std::fs::write(item_cache_path(), json);
            }
        }
    }
    let _ = ITEM_COSTS.set(map);
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct AllGameData {
    active_player: ActivePlayer,
    #[serde(default)]
    all_players: Vec<Player>,
    game_data: GameData,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct ActivePlayer {
    #[serde(default)]
    current_gold: f64,
    #[serde(default)]
    level: u32,
    #[serde(default)]
    summoner_name: String,
    #[serde(default)]
    riot_id: String,
    #[serde(default)]
    riot_id_game_name: String,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct Player {
    #[serde(default)]
    summoner_name: String,
    #[serde(default)]
    riot_id: String,
    #[serde(default)]
    champion_name: String,
    #[serde(default)]
    team: String,
    #[serde(default)]
    level: u32,
    #[serde(default)]
    is_dead: bool,
    #[serde(default)]
    scores: Scores,
    #[serde(default)]
    items: Vec<Item>,
    #[serde(default)]
    summoner_spells: SummonerSpells,
}

#[derive(Deserialize, Default)]
#[serde(rename_all = "camelCase")]
struct SummonerSpells {
    #[serde(default)]
    summoner_spell_one: SpellInfo,
    #[serde(default)]
    summoner_spell_two: SpellInfo,
}

#[derive(Deserialize, Default)]
#[serde(rename_all = "camelCase")]
struct SpellInfo {
    #[serde(default)]
    display_name: String,
}

#[derive(Deserialize, Default)]
struct Item {
    #[serde(default, rename = "itemID")]
    item_id: u32,
}

#[derive(Deserialize, Default)]
#[serde(rename_all = "camelCase")]
struct Scores {
    #[serde(default)]
    creep_score: f64,
    #[serde(default)]
    kills: u32,
    #[serde(default)]
    deaths: u32,
    #[serde(default)]
    assists: u32,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct GameData {
    #[serde(default)]
    game_time: f64,
    #[serde(default)]
    game_mode: String,
}

#[derive(Clone, Debug)]
pub struct LiveStats {
    pub game_time: f64,
    pub game_mode: String,
    pub champion: String,
    pub level: u32,
    pub cs: f64,
    pub cs_per_min: f64,
    pub gold: f64,
    pub gold_per_min: f64,
    pub kills: u32,
    pub deaths: u32,
    pub assists: u32,
    /// Kill participation: (kills + assists) / team kills, as a percentage.
    pub kill_participation: f64,
    /// Champion names of the enemy team (for the minimap tracker).
    pub enemies: Vec<String>,
    /// Enemy champions currently dead (they have no minimap icon while dead).
    pub dead_enemies: Vec<String>,
    /// Estimated team gold difference (our team minus enemy), based on item
    /// values from Data Dragon + CS and kill gold approximations.
    pub gold_diff_est: f64,
    /// (champion name, summoner spell display name, champion level) for every
    /// enemy player, used by the manual spell-cooldown buttons.
    pub enemy_spells: Vec<(String, String, u32)>,
}

impl LiveStats {
    pub fn clock(&self) -> String {
        let s = self.game_time.max(0.0) as u64;
        format!("{:02}:{:02}", s / 60, s % 60)
    }
}

pub fn api_base() -> String {
    std::env::var("LOL_API_URL")
        .unwrap_or_else(|_| "https://127.0.0.1:2999".to_string())
        .trim_end_matches('/')
        .to_string()
}

fn active_scores<'a>(data: &'a AllGameData) -> Option<&'a Player> {
    let ap = &data.active_player;
    data.all_players.iter().find(|p| {
        (!ap.riot_id.is_empty() && p.riot_id.eq_ignore_ascii_case(&ap.riot_id))
            || (!ap.summoner_name.is_empty()
                && p.summoner_name.eq_ignore_ascii_case(&ap.summoner_name))
            || (!ap.riot_id_game_name.is_empty()
                && p.riot_id.to_lowercase().starts_with(&ap.riot_id_game_name.to_lowercase()))
    })
}

fn to_stats(data: &AllGameData) -> LiveStats {
    let ap = &data.active_player;
    let gd = &data.game_data;
    let me = active_scores(data);
    let cs = me.map(|p| p.scores.creep_score).unwrap_or(0.0);
    let mins = (gd.game_time / 60.0).max(0.0);
    let kills = me.map(|p| p.scores.kills).unwrap_or(0);
    let deaths = me.map(|p| p.scores.deaths).unwrap_or(0);
    let assists = me.map(|p| p.scores.assists).unwrap_or(0);
    let my_team = me.map(|p| p.team.as_str()).unwrap_or("");
    let team_kills: u32 = if my_team.is_empty() {
        0
    } else {
        data.all_players
            .iter()
            .filter(|p| p.team == my_team)
            .map(|p| p.scores.kills)
            .sum()
    };
    let kill_participation = if team_kills > 0 {
        (kills + assists) as f64 / team_kills as f64 * 100.0
    } else {
        0.0
    };
    let enemies: Vec<String> = if my_team.is_empty() {
        Vec::new()
    } else {
        data.all_players
            .iter()
            .filter(|p| p.team != my_team && !p.champion_name.is_empty())
            .map(|p| p.champion_name.clone())
            .collect()
    };
    let dead_enemies: Vec<String> = if my_team.is_empty() {
        Vec::new()
    } else {
        data.all_players
            .iter()
            .filter(|p| p.team != my_team && p.is_dead && !p.champion_name.is_empty())
            .map(|p| p.champion_name.clone())
            .collect()
    };
    let enemy_spells: Vec<(String, String, u32)> = if my_team.is_empty() {
        Vec::new()
    } else {
        let mut v = Vec::new();
        for p in data
            .all_players
            .iter()
            .filter(|p| p.team != my_team && !p.champion_name.is_empty())
        {
            for sp in [
                &p.summoner_spells.summoner_spell_one.display_name,
                &p.summoner_spells.summoner_spell_two.display_name,
            ] {
                let name = sp.trim();
                let lower = name.to_ascii_lowercase();
                if !name.is_empty() && lower != "none" && !lower.contains("placeholder") {
                    v.push((p.champion_name.clone(), name.to_string(), p.level));
                }
            }
        }
        v
    };
    // Team gold estimate: item values + ~21g per CS + 300g per kill.
    let gold_diff_est = match ITEM_COSTS.get() {
        Some(costs) if !my_team.is_empty() => {
            let est = |team: &str| -> f64 {
                data.all_players
                    .iter()
                    .filter(|p| p.team == team)
                    .map(|p| {
                        let items: u64 = p
                            .items
                            .iter()
                            .map(|it| costs.get(&it.item_id).copied().unwrap_or(0))
                            .sum();
                        items as f64
                            + p.scores.creep_score * 21.0
                            + p.scores.kills as f64 * 300.0
                    })
                    .sum()
            };
            let enemy_team = data
                .all_players
                .iter()
                .map(|p| p.team.as_str())
                .find(|t| !t.is_empty() && *t != my_team)
                .unwrap_or("");
            if enemy_team.is_empty() {
                0.0
            } else {
                est(my_team) - est(enemy_team)
            }
        }
        _ => 0.0,
    };
    LiveStats {
        game_time: gd.game_time,
        game_mode: gd.game_mode.clone(),
        champion: me.map(|p| p.champion_name.clone()).unwrap_or_default(),
        level: ap.level,
        cs,
        cs_per_min: if mins > 0.0 { cs / mins } else { 0.0 },
        gold: ap.current_gold,
        gold_per_min: if mins > 0.0 { ap.current_gold / mins } else { 0.0 },
        kills,
        deaths,
        assists,
        kill_participation,
        enemies,
        dead_enemies,
        gold_diff_est,
        enemy_spells,
    }
}

pub fn build_client() -> reqwest::blocking::Client {
    reqwest::blocking::Client::builder()
        .danger_accept_invalid_certs(true)
        .timeout(Duration::from_millis(800))
        .build()
        .expect("failed to build HTTP client")
}

/// Fetch the current live stats. Returns Err when no game is running or the
/// response cannot be parsed.
pub fn fetch_live(client: &reqwest::blocking::Client) -> Result<LiveStats, String> {
    let url = format!("{}/liveclientdata/allgamedata", api_base());
    let resp = client
        .get(&url)
        .send()
        .and_then(|r| r.error_for_status())
        .map_err(|e| e.to_string())?;
    let data: AllGameData = resp.json().map_err(|e| e.to_string())?;
    if data.all_players.is_empty() {
        return Err("no game in progress".to_string());
    }
    Ok(to_stats(&data))
}
