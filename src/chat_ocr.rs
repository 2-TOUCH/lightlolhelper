// Screen OCR of the in-game chat log, used to auto-start summoner spell
// timers when the game (or a player ping) posts a line with a timestamp,
// champion name and spell cooldown, e.g.:
//   "24:34 Lillia (Lillia): Wait For Lillia Flash - 243s"
// Uses Windows.Media.Ocr through WinRT: no extra process, no network, no
// injection or memory reading.

#[derive(Clone, Debug, PartialEq)]
pub struct ChatSpell {
    pub champion: String,
    pub spell: String, // lower-case spell keyword: "flash", "teleport", ...
    pub remaining: Option<u64>,
    /// Chat timestamp ("09:20") â€” identical text in the log keeps the same
    /// stamp, a new occurrence gets a new one.
    pub stamp: String,
}

/// Spell keyword -> lower-case fragments that identify it in chat text.
const SPELL_KEYS: &[&str] = &[
    "flash",
    "teleport",
    "ignite",
    "barrier",
    "exhaust",
    "ghost",
    "cleanse",
    "clarity",
    "smite",
    "snowball",
    "mark",
    "flee",
];

fn parse_secs(s: &str) -> Option<u64> {
    // Grab the first number-like token (e.g. "243s", "2:43", "243,").
    let mut num = String::new();
    for c in s.trim().chars() {
        if c.is_ascii_digit() || c == ':' {
            num.push(c);
        } else if !num.is_empty() {
            break;
        }
    }
    if num.is_empty() {
        return None;
    }
    let val = if let Some((m, sec)) = num.split_once(':') {
        let m: u64 = m.parse().ok()?;
        let sec: u64 = sec.parse().ok()?;
        m * 60 + sec
    } else {
        num.parse::<u64>().ok()?
    };
    if val == 0 || val > 3600 {
        None
    } else {
        Some(val)
    }
}

fn norm_for_spell(s: &str) -> String {
    // Fold common OCR digit/letter confusions so "F1ash" still matches "flash".
    // (Case folding happens first; never map a real letter such as I -> l,
    // or "Ignite" would become "lgnite".)
    s.to_ascii_lowercase()
        .chars()
        .map(|c| match c {
            '1' | '|' | '!' => 'l',
            '0' => 'o',
            '5' => 's',
            other => other,
        })
        .collect()
}

fn letters_only(s: &str) -> String {
    norm_for_spell(s)
        .chars()
        .filter(|c| c.is_ascii_alphabetic())
        .collect()
}

fn edit_distance_str(a: &str, b: &str) -> usize {
    let a: Vec<char> = a.chars().collect();
    let b: Vec<char> = b.chars().collect();
    if a.is_empty() {
        return b.len();
    }
    if b.is_empty() {
        return a.len();
    }
    let mut prev: Vec<usize> = (0..=b.len()).collect();
    let mut cur = vec![0usize; b.len() + 1];
    for i in 1..=a.len() {
        cur[0] = i;
        for j in 1..=b.len() {
            let cost = if a[i - 1] == b[j - 1] { 0 } else { 1 };
            cur[j] = (prev[j] + 1).min(cur[j - 1] + 1).min(prev[j - 1] + cost);
        }
        std::mem::swap(&mut prev, &mut cur);
    }
    prev[b.len()]
}

fn alpha_tokens(segment: &str) -> Vec<String> {
    let mut out = Vec::new();
    let mut cur = String::new();
    for c in segment.chars() {
        if c.is_alphanumeric() {
            cur.push(c);
        } else if !cur.is_empty() {
            out.push(std::mem::take(&mut cur));
        }
    }
    if !cur.is_empty() {
        out.push(cur);
    }
    out
}

fn find_spell(segment: &str) -> Option<&'static str> {
    // Match whole words only. A sliding window over the joined letters
    // ("sylashas" contains "lash") used to "find" flash inside unrelated
    // chat lines such as "Sylas has stolen Varus's ultimate!".
    let tokens: Vec<String> = alpha_tokens(segment)
        .into_iter()
        .map(|t| norm_for_spell(&t))
        .filter(|t| t.chars().all(|c| c.is_ascii_alphabetic()))
        .collect();
    for tok in &tokens {
        for k in SPELL_KEYS {
            if tok == k {
                return Some(k);
            }
        }
    }
    // OCR sometimes mangles one letter ("F1ash" is folded by norm_for_spell;
    // "Flas", "Flasn", "1gnite" need a one-edit comparison). Only for spell
    // names of five or more letters, whole word, to avoid "dark" -> "mark".
    for tok in &tokens {
        let len = tok.chars().count();
        if len < 4 {
            continue;
        }
        for k in SPELL_KEYS {
            let kl = k.chars().count();
            if kl < 5 {
                continue;
            }
            if (len as isize - kl as isize).abs() <= 1 && edit_distance_str(tok, k) <= 1 {
                return Some(k);
            }
        }
    }
    None
}

/// True when an OCR line mentions any summoner spell keyword.
pub fn mentions_spell(line: &str) -> bool {
    find_spell(line).is_some()
}

/// Split OCR text into timestamp-delimited chat entries. The client prefixes
/// chat lines with "mm:ss", so entries can be split even when OCR breaks one
/// message across several text lines.
fn split_by_timestamp(text: &str) -> Vec<(String, String)> {
    let bytes = text.as_bytes();
    let mut cuts: Vec<usize> = Vec::new();
    let mut i = 0;
    while i < bytes.len() {
        if bytes[i].is_ascii_digit() {
            let start = i;
            let mut j = i;
            while j < bytes.len() && bytes[j].is_ascii_digit() {
                j += 1;
            }
            let digits = j - start;
            if (1..=2).contains(&digits) {
                let mut k = j;
                while k < bytes.len() && (bytes[k] == b' ' || bytes[k] == b'|') {
                    k += 1;
                }
                if k < bytes.len() && bytes[k] == b':' {
                    let mut m = k + 1;
                    while m < bytes.len() && (bytes[m] == b' ' || bytes[m] == b'|') {
                        m += 1;
                    }
                    let mut e = m;
                    while e < bytes.len() && bytes[e].is_ascii_digit() {
                        e += 1;
                    }
                    if e - m == 2 {
                        cuts.push(start);
                        i = e;
                        continue;
                    }
                }
            }
            i = j;
        } else {
            i += 1;
        }
    }
    let mut out = Vec::new();
    for (n, &start) in cuts.iter().enumerate() {
        let end = cuts.get(n + 1).copied().unwrap_or(text.len());
        if end > start {
            let raw = &text[start..end];
            // Normalise the leading timestamp ("09: 20" -> "09:20").
            let mut consumed = 0usize;
            let mut stamp = String::new();
            for (i, c) in raw.char_indices() {
                if c.is_ascii_digit() || c == ':' || c == ' ' {
                    if c != ' ' {
                        stamp.push(c);
                    }
                    consumed = i + c.len_utf8();
                } else {
                    break;
                }
            }
            let body = raw[consumed.min(raw.len())..].trim().to_string();
            out.push((stamp, body));
        }
    }
    if out.is_empty() && !text.trim().is_empty() {
        out.push((String::new(), text.trim().to_string()));
    }
    out
}

fn trailing_name(s: &str) -> String {
    // Drop trailing punctuation (e.g. OCR commas/quotes) before scanning back
    // over the name characters.
    let t = s.trim_end_matches(|c: char| {
        !(c.is_alphanumeric() || c == '.' || c == '\'' || c == '-' || c == '&')
    });
    let cut = t
        .char_indices()
        .rev()
        .take_while(|(_, c)| {
            c.is_alphanumeric() || *c == ' ' || *c == '.' || *c == '\'' || *c == '-' || *c == '&'
        })
        .last()
        .map(|(i, _)| i)
        .unwrap_or(t.len());
    t[cut..].trim().to_string()
}

/// Extract spell events from OCR chat lines. Lines arrive in screen order
/// (oldest at the top, newest at the bottom); for the same champion and spell
/// the most recent line wins.
fn clean_champ_name(s: &str) -> String {
    s.trim_matches(|c: char| !c.is_alphanumeric() && c != '\'' && c != '.' && c != '&' && c != '-')
        .trim()
        .to_string()
}

fn strip_leading_stamp(raw: &str) -> Option<(String, String)> {
    let mut consumed = 0usize;
    let mut stamp = String::new();
    let mut seen_colon = false;
    let mut digits_after = 0usize;
    for (i, c) in raw.char_indices() {
        if c.is_ascii_digit() {
            if seen_colon {
                digits_after += 1;
                if digits_after > 2 {
                    return None;
                }
            }
            stamp.push(c);
            consumed = i + c.len_utf8();
        } else if c == ':' && !seen_colon && !stamp.is_empty() {
            seen_colon = true;
            stamp.push(c);
            consumed = i + c.len_utf8();
        } else if c == ' ' && !stamp.is_empty() && !seen_colon {
            consumed = i + c.len_utf8();
        } else if c == ' ' && seen_colon && digits_after == 0 {
            consumed = i + c.len_utf8();
        } else {
            break;
        }
    }
    if seen_colon && digits_after == 2 {
        Some((stamp, raw[consumed.min(raw.len())..].to_string()))
    } else {
        None
    }
}

/// Ping transcriptions that are never a "spell used" event, even when OCR
/// glues a nearby "Flash" fragment onto them. "X has targeted Y - (Champion)"
/// is a generic target ping, "signals ..." is a smart ping, etc.
const NON_SPELL_EVENT_PHRASES: &[&str] = &[
    "hastargeted",
    "signals",
    "isontheway",
    "isasking",
    "wantstopush",
    "isdefending",
    "isfallingback",
    "enemyhasvision",
    "isonakillingspree",
    "isunstoppable",
    "isdominating",
    "isgodlike",
    "islegendary",
    "isonaramapage",
    "isonfire",
    "hasdraw",
    "hasshutdown",
    "hasslain",
    "purchased",
    "questcomplete",
    "hasagreed",
    "signalsretreat",
    "needvision",
    "assistance",
];

/// Words that show up as fake "champion names" when OCR loses the real one.
const NON_CHAMPION_TOKENS: &[&str] = &[
    "used", "use", "usd", "ust", "ysed", "has", "had", "have", "targeted", "target", "targetting",
    "wait", "for", "the", "and", "with", "signals", "signal", "pings", "ping", "purchased",
    "purchase", "quest", "complete", "completed", "cooldown", "ready", "range", "charges",
    "charge", "enemy", "enemies", "vision", "way", "asking", "assistance", "push", "forward",
    "defending", "falling", "back", "retreat", "missing", "slain", "shut", "down", "first",
    "blood", "spree", "rampage", "unstoppable", "dominating", "godlike", "legendary", "fire",
    "double", "triple", "quadra", "penta", "surrender", "agreed", "you", "your", "team", "all",
    "chat", "enabled", "can", "only", "change", "this", "settings", "type", "help", "list",
    "commands", "spotted", "level", "kills", "kill", "shop", "item", "items", "ally", "allied",
    "turret", "structure", "inhibitor", "nexus", "dragon", "baron", "herald", "void", "grubs",
    "scuttle", "crab", "monster", "spell", "spells", "ward", "wards", "recall", "status", "is",
    "on", "in", "at", "to", "of", "a", "an",
];

fn champion_token_ok(s: &str) -> bool {
    if s.chars().filter(|c| c.is_alphabetic()).count() < 3 {
        return false;
    }
    let norm: String = s
        .chars()
        .flat_map(|c| c.to_lowercase())
        .filter(|c| c.is_alphanumeric())
        .collect();
    if SPELL_KEYS.iter().any(|k| norm.contains(k)) {
        return false;
    }
    for tok in s.split(|c: char| !(c.is_alphabetic() || c == '\'' || c == '.' || c == '&' || c == '-')) {
        if tok.is_empty() {
            continue;
        }
        let tl = tok.to_lowercase();
        if NON_CHAMPION_TOKENS.contains(&tl.as_str()) || SPELL_KEYS.contains(&tl.as_str()) {
            return false;
        }
    }
    true
}

fn parse_chat_segment(seg: &str, stamp: &str, fallback_name: &str) -> Option<ChatSpell> {
    let seg = seg.trim();
    let spell = find_spell(seg)?;
    // A merged timestamp segment can glue a spell word from another chat
    // line onto a non-spell ping ("Sylas (Sylas) has targeted Malzahar -
    // (Malzahar)" + "Flash"). Those pings are not spell-use events.
    let seg_l_all = letters_only(seg);
    if NON_SPELL_EVENT_PHRASES
        .iter()
        .any(|p| seg_l_all.contains(p))
    {
        return None;
    }
    let (sender, message) = match (seg.find('('), seg.find(')')) {
        (Some(a), Some(b)) if b > a + 1 => {
            let sender_part = seg[a + 1..b].trim().to_string();
            let rest = seg[b + 1..].trim_start();
            let message = rest.strip_prefix(':').unwrap_or(rest).trim().to_string();
            (sender_part, message)
        }
        _ => (String::new(), seg.to_string()),
    };
    let msg = if message.is_empty() { seg.to_string() } else { message };
    let msg_lower = msg.to_lowercase();
    let mut target = {
        let after_wait = if let Some(rest) = msg_lower.strip_prefix("wait for ") {
            Some(msg[msg.len() - rest.len()..].to_string())
        } else {
            None
        };
        let before_used = if msg_lower.starts_with("used ") {
            Some(String::new())
        } else {
            msg_lower.find(" used ").map(|i| msg[..i].to_string())
        };
        if let Some(w) = after_wait {
            trailing_name(&split_at_spell(&w))
        } else if let Some(u) = before_used {
            trailing_name(&u)
        } else {
            let head = split_at_spell(&msg);
            trailing_name(&head)
        }
    };
    if clean_champ_name(&target).chars().filter(|c| c.is_alphabetic()).count() < 3 {
        if let Some(n) = first_name_after_spell(&msg, spell) {
            target = n;
        }
    }
    let target_clean = clean_champ_name(&target);
    let fallback_clean = clean_champ_name(fallback_name);
    let sender_clean = clean_champ_name(&sender);
    let champ = if champion_token_ok(&target_clean) {
        target_clean
    } else if champion_token_ok(&fallback_clean) {
        fallback_clean
    } else if champion_token_ok(&sender_clean) {
        sender_clean
    } else {
        return None;
    };
    let remaining = remaining_after_spell(seg, spell);
    let seg_l = letters_only(seg);
    let has_phrase = remaining.is_some()
        || seg_l.contains("used")
        || seg_l.contains("usd")
        || seg_l.contains("waitfor");
    if !has_phrase {
        // Colour-mask OCR often keeps only "<Champion> <Spell>" from a ping.
        // Accept that short form when a real champion name precedes the spell.
        let words = seg.split_whitespace().count();
        if words > 4 || champ.chars().filter(|c| c.is_alphabetic()).count() < 3 {
            return None;
        }
    }
    Some(ChatSpell {
        champion: champ,
        spell: spell.to_string(),
        remaining,
        stamp: stamp.to_string(),
    })
}

/// Extract spell events from OCR chat lines. Lines arrive in screen order
/// (oldest at the top, newest at the bottom); for the same champion and spell
/// the most recent line wins. Handles both timestamp-prefixed chat entries and
/// bare lines (the raw OCR pass often drops timestamps).
pub fn parse_spell_lines(lines: &[String]) -> Vec<ChatSpell> {
    let joined = lines
        .iter()
        .map(|s| s.trim())
        .filter(|s| !s.is_empty())
        .collect::<Vec<_>>()
        .join(" ");
    let mut latest: Vec<ChatSpell> = Vec::new();
    let mut merge = |ev: ChatSpell| {
        if let Some(existing) = latest
            .iter_mut()
            .find(|e| e.champion.eq_ignore_ascii_case(&ev.champion) && e.spell == ev.spell)
        {
            *existing = ev;
        } else {
            latest.push(ev);
        }
    };
    // 1) Timestamp-delimited entries (handles fields spread across OCR lines).
    let segments = split_by_timestamp(&joined);
    let mut pending_name: Option<String> = None;
    for (stamp, seg) in segments {
        if find_spell(&seg).is_none() {
            let message = match (seg.find('('), seg.find(')')) {
                (Some(a), Some(b)) if b > a + 1 => {
                    let rest = seg[b + 1..].trim_start();
                    rest.strip_prefix(':').unwrap_or(rest).trim().to_string()
                }
                _ => seg.clone(),
            };
            let t = trailing_name(&message);
            let words = t.split_whitespace().count();
            let letters = t.chars().filter(|c| c.is_alphabetic()).count();
            if words >= 1 && words <= 2 && letters >= 3 && t.len() <= 20 {
                pending_name = Some(t);
            }
            continue;
        }
        if let Some(ev) = parse_chat_segment(&seg, &stamp, pending_name.as_deref().unwrap_or("")) {
            merge(ev);
        }
        pending_name = None;
    }
    // 2) Line-by-line fallback (bare lines without timestamps, e.g. the raw pass
    // reading "Teemo used Flash" or "Nami used Flash" on its own).
    let mut cur_stamp = String::new();
    let mut cur_stamp_ok = false;
    for raw in lines {
        let line = raw.trim();
        if line.is_empty() {
            continue;
        }
        let (stamp, body) = match strip_leading_stamp(line) {
            Some((s, rest)) => {
                cur_stamp = s.clone();
                // A non-spell ping line ("has targeted ...", "signals ...")
                // must not lend its timestamp to a stray spell fragment on
                // the next OCR line.
                let rest_l = letters_only(&rest);
                cur_stamp_ok = !NON_SPELL_EVENT_PHRASES
                    .iter()
                    .any(|p| rest_l.contains(p));
                (s, rest)
            }
            None => {
                let inherited = if cur_stamp_ok {
                    cur_stamp.clone()
                } else {
                    String::new()
                };
                (inherited, line.to_string())
            }
        };
        if let Some(ev) = parse_chat_segment(&body, &stamp, "") {
            merge(ev);
        }
    }
    latest
}

/// Text before the first spell keyword in a message (e.g. "Lillia " in
/// "Lillia Flash - 243s").

/// Text before the first spell keyword in a message (e.g. "Lillia " in
/// "Lillia Flash - 243s").
/// Seconds written right after the spell keyword: "Flash - 243s", "Flash: 2:43",
/// "Flash 243". Returns None when the next token isn't a number.
fn remaining_after_spell(seg: &str, spell: &str) -> Option<u64> {
    let lower = seg.to_ascii_lowercase();
    let pos = lower.find(spell)?;
    let after = &seg[pos + spell.len()..];
    let mut chars = after.chars().peekable();
    // Skip spaces and a single separator.
    while matches!(chars.peek(), Some(' ') | Some('\t')) {
        chars.next();
    }
    if matches!(chars.peek(), Some('-') | Some('\u{2013}') | Some('\u{2014}') | Some('~') | Some(':') | Some('(')) {
        chars.next();
    }
    while matches!(chars.peek(), Some(' ') | Some('\t')) {
        chars.next();
    }
    let mut num = String::new();
    while let Some(&c) = chars.peek() {
        if c.is_ascii_digit() || (c == ':' && !num.is_empty()) {
            num.push(c);
            chars.next();
        } else {
            break;
        }
    }
    if num.is_empty() {
        return None;
    }
    // A single trailing 's' is allowed; require it or end/punctuation so we
    // don't grab the first digits of an unrelated word.
    match chars.peek() {
        None | Some('s') | Some('S') | Some(')') | Some('.') | Some(',') | Some(' ') => {}
        _ => return None,
    }
    let val = parse_secs(&num)?;
    Some(val)
}

/// Name immediately following the spell word: "used Exhaust Heimerdinger"
/// (OCR sometimes puts the champion name after the spell instead of before).
fn first_name_after_spell(msg: &str, spell: &str) -> Option<String> {
    let lower = msg.to_ascii_lowercase();
    let pos = lower.find(spell)?;
    let after = &msg[pos + spell.len()..];
    let mut it = after.chars();
    while matches!(it.clone().next(), Some(' ') | Some('\t')) {
        it.next();
    }
    if matches!(
        it.clone().next(),
        Some('-') | Some(':') | Some(',') | Some('.') | Some('~')
    ) {
        it.next();
    }
    while matches!(it.clone().next(), Some(' ') | Some('\t')) {
        it.next();
    }
    let rest: String = it.collect();
    if !rest.chars().next().map(|c| c.is_alphabetic()).unwrap_or(false) {
        return None;
    }
    let mut cut = 0usize;
    let mut words = 0usize;
    let mut in_word = false;
    for (i, c) in rest.char_indices() {
        if c.is_alphabetic() || c == '\'' || c == '.' || c == '&' || c == '-' {
            cut = i + c.len_utf8();
            if !in_word {
                in_word = true;
                words += 1;
            }
        } else if c == ' ' {
            cut = i + 1;
            in_word = false;
        } else {
            break;
        }
        if words > 2 || cut > 22 {
            return None;
        }
    }
    let name = rest[..cut].trim().to_string();
    if words == 0 || name.chars().filter(|c| c.is_alphabetic()).count() < 3 {
        None
    } else {
        Some(name)
    }
}

fn split_at_spell(msg: &str) -> String {
    let mut offset = 0usize;
    for word in msg.split_whitespace() {
        let Some(pos) = msg[offset..].find(word) else {
            continue;
        };
        let abs = offset + pos;
        offset = abs + word.len();
        let lw = letters_only(word);
        if lw.len() < 3 {
            continue;
        }
        for k in SPELL_KEYS {
            if lw.contains(k) || (k.len() >= 4 && edit_distance_str(&lw, k) <= 1) {
                return msg[..abs].to_string();
            }
        }
    }
    msg.to_string()
}

#[cfg(windows)]
mod winrt_ocr {
    use std::cell::RefCell;
    use windows::Globalization::Language;
    use windows::Graphics::Imaging::{BitmapPixelFormat, SoftwareBitmap};
    use windows::Media::Ocr::OcrEngine;
    use windows::Storage::Streams::DataWriter;
    use windows::Win32::System::WinRT::{RO_INIT_MULTITHREADED, RoInitialize};

    thread_local! {
        static ENGINE: RefCell<Option<OcrEngine>> = RefCell::new(None);
    }

    /// Preprocess the crop and upscale 2x (nearest).
    /// mode 0: threshold to crisp black text on white (best for the white body
    ///         text); mode 1: autocontrast light-on-dark (recovers dim/coloured
    ///         champion names that the threshold loses).
    fn preprocess(width: i32, height: i32, bgra: &[u8], mode: u8) -> (i32, i32, Vec<u8>) {
        const THRESH: u32 = 150;
        const UP: usize = 2;
        let w = width as usize;
        let h = height as usize;
        let nw = w * UP;
        let nh = h * UP;
        if mode == 3 {
            // Raw pass: untouched colours (Windows OCR sometimes handles the
            // original frame better than any mask).
            let mut out = vec![0u8; w * h * 4];
            for i in 0..w * h {
                out[i * 4] = bgra[i * 4];
                out[i * 4 + 1] = bgra[i * 4 + 1];
                out[i * 4 + 2] = bgra[i * 4 + 2];
                out[i * 4 + 3] = 255;
            }
            return (width, height, out);
        }
        if mode == 4 {
            // Warm-colour mask: spell pings render the champion name in red
            // and the spell in orange (warm pixels: red well above blue).
            // Backgrounds are usually cool/blue, so this isolates the coloured
            // ping text that the luminance/white masks miss entirely.
            let mut out = vec![255u8; nw * nh * 4];
            for y in 0..h {
                for x in 0..w {
                    let i = (y * w + x) * 4;
                    let b = bgra[i] as i32;
                    let g = bgra[i + 1] as i32;
                    let r = bgra[i + 2] as i32;
                    let warm = r > b + 15 && r > 70;
                    if warm {
                        for dy in 0..UP {
                            for dx in 0..UP {
                                let di = ((y * UP + dy) * nw + (x * UP + dx)) * 4;
                                out[di] = 0;
                                out[di + 1] = 0;
                                out[di + 2] = 0;
                                out[di + 3] = 255;
                            }
                        }
                    }
                }
            }
            return (nw as i32, nh as i32, out);
        }
        let mut img = vec![255u8; nw * nh * 4];
        if mode != 1 {
            for y in 0..h {
                for x in 0..w {
                    let i = (y * w + x) * 4;
                    let b = bgra[i] as u32;
                    let g = bgra[i + 1] as u32;
                    let r = bgra[i + 2] as u32;
                    let is_text = if mode == 2 {
                        // Mode 2: near-white text only (min channel high and
                        // low saturation) â€” survives bright game backgrounds
                        // where the luminance threshold drowns.
                        let mn = r.min(g).min(b);
                        let mx = r.max(g).max(b);
                        mn > 165 && mx.saturating_sub(mn) < 70
                    } else {
                        let lum = (299 * r + 587 * g + 114 * b) / 1000;
                        lum > THRESH
                    };
                    if is_text {
                        for dy in 0..UP {
                            for dx in 0..UP {
                                let di = ((y * UP + dy) * nw + (x * UP + dx)) * 4;
                                img[di] = 0;
                                img[di + 1] = 0;
                                img[di + 2] = 0;
                                img[di + 3] = 255;
                            }
                        }
                    }
                }
            }
        } else {
            // Autocontrast grayscale light-on-dark, 2x bilinear upscale and a
            // light 3x3 sharpen: recovers dim/coloured champion names that the
            // hard threshold loses.
            let mut mn = 255u32;
            let mut mx = 0u32;
            let mut lumv = vec![0u32; w * h];
            for y in 0..h {
                for x in 0..w {
                    let i = (y * w + x) * 4;
                    let b = bgra[i] as u32;
                    let g = bgra[i + 1] as u32;
                    let r = bgra[i + 2] as u32;
                    let lum = (299 * r + 587 * g + 114 * b) / 1000;
                    lumv[y * w + x] = lum;
                    if lum < mn {
                        mn = lum;
                    }
                    if lum > mx {
                        mx = lum;
                    }
                }
            }
            let range = (mx.saturating_sub(mn)).max(1);
            let mut gv = vec![0u8; w * h];
            for i in 0..w * h {
                gv[i] = ((lumv[i].saturating_sub(mn)) * 255 / range).min(255) as u8;
            }
            // Catmull-Rom bicubic 2x (separable), then light unsharp mask.
            let cubic = |t: f32| -> [f32; 4] {
                // weights for samples at -1, 0, 1, 2
                [
                    -0.5 * t * t * t + t * t - 0.5 * t,
                    1.5 * t * t * t - 2.5 * t * t + 1.0,
                    -1.5 * t * t * t + 2.0 * t * t + 0.5 * t,
                    0.5 * t * t * t - 0.5 * t * t,
                ]
            };
            let gate = |v: f32| -> f32 { v.clamp(0.0, 255.0) };
            // horizontal pass: w -> nw
            let mut h1 = vec![0f32; nw * h];
            for y in 0..h {
                for x in 0..nw {
                    let sx = (x as f32 + 0.5) / UP as f32 - 0.5;
                    let ix = sx.floor() as i32;
                    let t = sx - ix as f32;
                    let wt = cubic(t);
                    let mut acc = 0.0f32;
                    for k in -1..=2 {
                        let px = (ix + k).clamp(0, w as i32 - 1) as usize;
                        acc += gv[y * w + px] as f32 * wt[(k + 1) as usize];
                    }
                    h1[y * nw + x] = gate(acc);
                }
            }
            // vertical pass: h -> nh
            let mut up = vec![0f32; nw * nh];
            for y in 0..nh {
                let sy = (y as f32 + 0.5) / UP as f32 - 0.5;
                let iy = sy.floor() as i32;
                let t = sy - iy as f32;
                let wt = cubic(t);
                for x in 0..nw {
                    let mut acc = 0.0f32;
                    for k in -1..=2 {
                        let py = (iy + k).clamp(0, h as i32 - 1) as usize;
                        acc += h1[py * nw + x] * wt[(k + 1) as usize];
                    }
                    up[y * nw + x] = gate(acc);
                }
            }
            // unsharp: v + (v - boxblur3x3) * 1.5
            let at = |x: i32, y: i32| -> f32 {
                let cx = x.clamp(0, nw as i32 - 1) as usize;
                let cy = y.clamp(0, nh as i32 - 1) as usize;
                up[cy * nw + cx]
            };
            for y in 0..nh {
                for x in 0..nw {
                    let c = at(x as i32, y as i32);
                    let mut b = 0.0f32;
                    for dy in -1..=1 {
                        for dx in -1..=1 {
                            b += at(x as i32 + dx, y as i32 + dy);
                        }
                    }
                    b /= 9.0;
                    let v = (c + (c - b) * 1.5).clamp(0.0, 255.0) as u8;
                    let di = (y * nw + x) * 4;
                    img[di] = v;
                    img[di + 1] = v;
                    img[di + 2] = v;
                    img[di + 3] = 255;
                }
            }
        }
        (nw as i32, nh as i32, img)
    }

    pub fn recognize(width: i32, height: i32, bgra: &[u8], mode: u8) -> Vec<String> {
        if width <= 0 || height <= 0 || bgra.len() < (width as usize) * (height as usize) * 4 {
            return Vec::new();
        }
        let (ow, oh, obgra) = preprocess(width, height, bgra, mode);
        let (width, height, bgra) = (ow, oh, obgra.as_slice());
        unsafe {
            let _ = RoInitialize(RO_INIT_MULTITHREADED);
            ENGINE.with(|cell| {
                let mut guard = cell.borrow_mut();
                if guard.is_none() {
                    let lang = Language::CreateLanguage(&windows::core::HSTRING::from("en-US"));
                    let eng = lang
                        .map_err(|_| ())
                        .and_then(|lang| {
                            OcrEngine::TryCreateFromLanguage(&lang).map_err(|_| ())
                        })
                        .or_else(|_| {
                            OcrEngine::TryCreateFromUserProfileLanguages().map_err(|_| ())
                        });
                    match eng {
                        Ok(e) => *guard = Some(e),
                        Err(_) => return Vec::new(),
                    }
                }
                let Some(engine) = guard.as_ref() else {
                    return Vec::new();
                };
                let writer = match DataWriter::new() {
                    Ok(w) => w,
                    Err(_) => return Vec::new(),
                };
                if writer.WriteBytes(bgra).is_err() {
                    return Vec::new();
                }
                let buffer = match writer.DetachBuffer() {
                    Ok(b) => b,
                    Err(_) => return Vec::new(),
                };
                let bitmap = match SoftwareBitmap::CreateCopyFromBuffer(
                    &buffer,
                    BitmapPixelFormat::Bgra8,
                    width,
                    height,
                ) {
                    Ok(b) => b,
                    Err(_) => return Vec::new(),
                };
                let result = match engine.RecognizeAsync(&bitmap).and_then(|op| op.join()) {
                    Ok(r) => r,
                    Err(_) => return Vec::new(),
                };
                let mut out = Vec::new();
                if let Ok(lines) = result.Lines() {
                    for line in lines {
                        if let Ok(t) = line.Text() {
                            let s = t.to_string_lossy();
                            if !s.trim().is_empty() {
                                out.push(s);
                            }
                        }
                    }
                }
                out
            })
        }
    }
}

/// OCR a BGRA crop and return the non-empty text lines.
/// mode 0 = thresholded (default), mode 1 = autocontrast fallback pass.
pub fn ocr_bgra_mode(width: i32, height: i32, bgra: &[u8], mode: u8) -> Vec<String> {
    #[cfg(windows)]
    {
        winrt_ocr::recognize(width, height, bgra, mode)
    }
    #[cfg(not(windows))]
    {
        let _ = (width, height, bgra, mode);
        Vec::new()
    }
}

pub fn ocr_bgra(width: i32, height: i32, bgra: &[u8]) -> Vec<String> {
    ocr_bgra_mode(width, height, bgra, 0)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn lines(v: &[&str]) -> Vec<String> {
        v.iter().map(|s| s.to_string()).collect()
    }

    // 2026-12-23: "has targeted" ping line merged by OCR with a "Flash"
    // fragment from another chat line produced a bogus Malzahar Flash event
    // at 08:36 (the champion did not flash). A generic target ping is not a
    // spell-use event, and a champion token that swallowed ping words must
    // never be reported as an event.
    #[test]
    fn targeted_ping_merged_with_flash_fragment_is_not_an_event() {
        let evs = parse_spell_lines(&lines(&[
            "08:36 Sylas (Sylas) has targeted Malzahar - Malzahar",
            "Ahri (Ahri): Malzahar Flash",
        ]));
        assert!(
            !evs.iter().any(|e| e.stamp == "08:36"),
            "targeted ping must not become a flash event: {evs:?}"
        );
        assert!(
            !evs.iter()
                .any(|e| e.champion.to_lowercase().contains("targeted")),
            "champion must never be a ping verb: {evs:?}"
        );
    }

    #[test]
    fn targeted_ping_with_bare_flash_fragment_is_not_an_event() {
        let evs = parse_spell_lines(&lines(&[
            "08:36 Sylas (Sylas) has targeted Malzahar -",
            "Flash",
        ]));
        assert!(
            evs.is_empty(),
            "has-targeted ping plus stray Flash must not create an event: {evs:?}"
        );
    }

    #[test]
    fn used_flash_ping_parses_with_sender_champion() {
        let evs = parse_spell_lines(&lines(&["26:27 Sion (Sion):", "used Flash"]));
        assert_eq!(evs.len(), 1, "{evs:?}");
        assert_eq!(evs[0].champion.to_lowercase(), "sion");
        assert_eq!(evs[0].spell, "flash");
        assert_eq!(evs[0].stamp, "26:27");
    }

    #[test]
    fn wait_for_ping_parses_target_and_remaining() {
        let evs = parse_spell_lines(&lines(&[
            "24:34 Lillia (Lillia): Wait For Lillia Flash - 243s",
        ]));
        assert_eq!(evs.len(), 1, "{evs:?}");
        assert_eq!(evs[0].champion.to_lowercase(), "lillia");
        assert_eq!(evs[0].spell, "flash");
        assert_eq!(evs[0].remaining, Some(243));
    }

    #[test]
    fn scoreboard_spell_ping_parses_target() {
        let evs = parse_spell_lines(&lines(&["03:08 Darius (Darius): Yone Flash"]));
        assert_eq!(evs.len(), 1, "{evs:?}");
        assert_eq!(evs[0].champion.to_lowercase(), "yone");
        assert_eq!(evs[0].spell, "flash");
        assert_eq!(evs[0].stamp, "03:08");
    }

    #[test]
    fn bare_used_flash_without_name_is_not_an_event() {
        let evs = parse_spell_lines(&lines(&["used Flash", "used Flash"]));
        assert!(evs.is_empty(), "bare 'used Flash' has no champion: {evs:?}");
    }

    // "sylas has" contains "lash": the old sliding-window match turned these
    // unrelated chat lines into Flash events for Sylas / Varus.
    #[test]
    fn sylas_stolen_ultimate_line_is_not_a_flash_event() {
        let evs = parse_spell_lines(&lines(&[
            "09:58 Sylas has stolen Varus's ultimate!",
            "13:45 Sylas has stolen Malzahar's ultimate!",
        ]));
        assert!(evs.is_empty(), "stolen-ultimate lines are not spell events: {evs:?}");
    }

    // "Dark Seal" is one edit away from "mark" (snowball).
    #[test]
    fn dark_seal_purchase_is_not_a_mark_event() {
        let evs = parse_spell_lines(&lines(&["03:36 Lillia (Lillia) purchased Dark Seal"]));
        assert!(evs.is_empty(), "purchase line must not read as Mark: {evs:?}");
    }

    #[test]
    fn split_sender_line_and_used_flash_still_parse() {
        let evs = parse_spell_lines(&lines(&["26:27 Sion (Sion):", "used Flash"]));
        assert_eq!(evs.len(), 1, "{evs:?}");
        assert_eq!(evs[0].champion.to_lowercase(), "sion");
        assert_eq!(evs[0].stamp, "26:27");
    }

    #[test]
    fn ocr_digit_fold_still_finds_flash() {
        let evs = parse_spell_lines(&lines(&["12:08 Malzahar F1ash"]));
        assert_eq!(evs.len(), 1, "{evs:?}");
        assert_eq!(evs[0].champion.to_lowercase(), "malzahar");
        assert_eq!(evs[0].spell, "flash");
    }
}
