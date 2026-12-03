use crate::matching::{
    romanized, score_lyric_candidate, search_terms, song_identity, strip_edition_and_live_tags,
};
use crate::model::{FetchError, LyricsDoc, MAX_TEXT};
use crate::parser::{
    attach_translation, lyrics_from_text, parse_lrc, parse_ms_timed_lines, parse_plain,
};
use std::io::Read;
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::Duration;

fn urlencode(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    for b in s.as_bytes() {
        match b {
            b'A'..=b'Z' | b'a'..=b'z' | b'0'..=b'9' | b'-' | b'_' | b'.' | b'~' => {
                out.push(*b as char)
            }
            b' ' => out.push_str("%20"),
            _ => out.push_str(&format!("%{b:02X}")),
        }
    }
    out
}

fn request_json(
    url: &str,
    referer: &str,
    retry: bool,
    net_counter: &AtomicU64,
) -> Result<serde_json::Value, FetchError> {
    let agents = pawkit_core::net::build_http_agents_for_url(
        url,
        Duration::from_secs(4),
        Duration::from_secs(6),
    );
    let mut last_err = FetchError::Unavailable("网络连接失败".into());
    for agent in &agents {
        net_counter.fetch_add(1, Ordering::Relaxed);
        let mut req = agent.get(url).set(
            "User-Agent",
            concat!("Pawkit/", env!("CARGO_PKG_VERSION"), " (Windows)"),
        );
        if !referer.is_empty() {
            req = req.set("Referer", referer);
        }
        req = req.set("Accept", "application/json");
        let mut res = req.clone().call();
        if retry
            && res.as_ref().is_err_and(|e| {
                matches!(
                    e,
                    ureq::Error::Transport(_)
                        | ureq::Error::Status(408 | 500 | 502 | 503 | 504, _)
                )
            })
        {
            std::thread::sleep(Duration::from_millis(180));
            net_counter.fetch_add(1, Ordering::Relaxed);
            res = req.call();
        }
        match res {
            Ok(response) => {
                let mut text = String::new();
                response
                    .into_reader()
                    .take((2 * MAX_TEXT + 1) as u64)
                    .read_to_string(&mut text)
                    .map_err(|e| FetchError::InvalidResponse(e.to_string()))?;
                if text.len() > 2 * MAX_TEXT {
                    return Err(FetchError::InvalidResponse("歌词响应超过大小上限".into()));
                }
                match serde_json::from_str(&text) {
                    Ok(v) => return Ok(v),
                    Err(e) => {
                        last_err = FetchError::InvalidResponse(e.to_string());
                    }
                }
            }
            Err(ureq::Error::Status(404, _)) => {
                return Err(FetchError::NotFound);
            }
            Err(ureq::Error::Status(code, _)) => {
                last_err = FetchError::Unavailable(format!("服务返回 HTTP {code}"));
            }
            Err(ureq::Error::Transport(_)) => {
                last_err = FetchError::Unavailable("网络连接失败".into());
            }
        }
    }
    Err(last_err)
}

pub(crate) fn netease_candidates(items: &[serde_json::Value], track: &str, artist: &str, duration: f64) -> Vec<u64> {
    let mut matches: Vec<(u64, u8, bool, f64)> = Vec::new();
    for item in items {
        let Some(id) = item.get("id").and_then(|v| v.as_u64()) else {
            continue;
        };
        let name = item.get("name").and_then(|v| v.as_str()).unwrap_or_default();
        let Some(artists) = item
            .get("artists")
            .or_else(|| item.get("ar"))
            .and_then(|v| v.as_array())
        else {
            continue;
        };
        let names = artists
            .iter()
            .filter_map(|a| a.get("name")?.as_str())
            .collect::<Vec<_>>()
            .join("、");
        let cand_dur = item
            .get("duration")
            .or_else(|| item.get("dt"))
            .and_then(|v| v.as_f64())
            .unwrap_or_default()
            / 1000.0;
        let Some((tier, not_exact, diff)) =
            score_lyric_candidate(track, artist, name, &names, duration, cand_dur)
        else {
            continue;
        };
        matches.push((id, tier, not_exact, diff));
    }
    if let Some(best_tier) = matches.iter().map(|m| m.1).min() {
        if best_tier == 0 {
            matches.retain(|m| m.1 == 0);
        } else {
            matches.retain(|m| m.1 <= best_tier.saturating_add(1));
        }
    }
    matches.sort_by(|a, b| a.1.cmp(&b.1).then(a.2.cmp(&b.2)).then(a.3.total_cmp(&b.3)));
    matches.into_iter().map(|(id, _, _, _)| id).take(3).collect()
}

pub(crate) fn parse_netease_lyric_json(
    res: &serde_json::Value,
    with_trans: bool,
) -> Result<LyricsDoc, FetchError> {
    if res.get("code").and_then(|v| v.as_i64()) != Some(200) {
        return Err(FetchError::Unavailable("网易云取词未成功".into()));
    }
    if res.get("pureMusic").and_then(|v| v.as_bool()) == Some(true) {
        return Ok(LyricsDoc {
            lines: Vec::new(),
            line_words: Vec::new(),
            synced: true,
            instrumental: true,
            source_label: "网易云".into(),
        });
    }
    if res.get("nolyric").and_then(|v| v.as_bool()) == Some(true)
        || res.get("uncollected").and_then(|v| v.as_bool()) == Some(true)
    {
        return Err(FetchError::NotFound);
    }
    let lrc_raw = res
        .pointer("/lrc/lyric")
        .and_then(|v| v.as_str())
        .filter(|s| !s.trim().is_empty());
    let yrc_raw = res
        .pointer("/yrc/lyric")
        .and_then(|v| v.as_str())
        .filter(|s| !s.trim().is_empty());
    let mut doc = if let Some(yrc) = yrc_raw {
        let yrc_doc = parse_ms_timed_lines(yrc).unwrap_or_else(|| lyrics_from_text(yrc));
        if yrc_doc.synced && yrc_doc.has_word_timings() {
            yrc_doc
        } else if let Some(lrc) = lrc_raw {
            let lrc_doc = lyrics_from_text(lrc);
            if lrc_doc.synced {
                lrc_doc
            } else if yrc_doc.synced {
                yrc_doc
            } else {
                lrc_doc
            }
        } else {
            yrc_doc
        }
    } else if let Some(lrc) = lrc_raw {
        lyrics_from_text(lrc)
    } else {
        return Err(FetchError::NotFound);
    };
    doc.source_label = "网易云".into();
    if with_trans {
        let tr = res
            .pointer("/tlyric/lyric")
            .and_then(|v| v.as_str())
            .filter(|s| !s.trim().is_empty())
            .or_else(|| {
                res.pointer("/ytlrc/lyric")
                    .and_then(|v| v.as_str())
                    .filter(|s| !s.trim().is_empty())
            });
        if let Some(tr) = tr {
            attach_translation(&mut doc, tr);
        }
    }
    Ok(doc)
}

pub(crate) fn fetch_netease_song(
    base: &str,
    id: u64,
    with_trans: bool,
    net_counter: &AtomicU64,
) -> Result<LyricsDoc, FetchError> {
    let url = format!("{base}/api/song/lyric?id={id}&lv=-1&kv=-1&tv=-1&yv=-1");
    let res = request_json(&url, base, false, net_counter)?;
    parse_netease_lyric_json(&res, with_trans)
}

fn build_search_queries(track: &str, artist: &str) -> Vec<String> {
    let (qt, qa) = search_terms(track, artist);
    let mut queries = vec![format!("{qt} {qa}")];
    let stripped = strip_edition_and_live_tags(track);
    if !stripped.is_empty() && stripped != qt {
        queries.push(format!("{stripped} {qa}"));
    }
    if !qt.is_empty() && !queries.contains(&qt) {
        queries.push(qt);
    }
    queries
}

fn fetch_netease(
    base: &str,
    track: &str,
    artist: &str,
    duration: f64,
    with_trans: bool,
    net_counter: &AtomicU64,
) -> Result<LyricsDoc, FetchError> {
    let mut candidates = Vec::new();
    for (i, query) in build_search_queries(track, artist).into_iter().enumerate() {
        let url = format!("{base}/api/search/get/web?s={}&type=1&limit=24", urlencode(&query));
        let res = match request_json(&url, base, false, net_counter) {
            Ok(v) => v,
            Err(e) if i == 0 => return Err(e),
            Err(_) => break,
        };
        if res.get("code").and_then(|v| v.as_i64()) != Some(200) {
            if i == 0 {
                return Err(FetchError::Unavailable("网易云搜索未成功".into()));
            }
            break;
        }
        let items = res
            .pointer("/result/songs")
            .and_then(|v| v.as_array())
            .cloned()
            .unwrap_or_default();
        candidates = netease_candidates(&items, track, artist, duration);
        if !candidates.is_empty() {
            break;
        }
    }
    let mut plain = None;
    let mut failure = FetchError::NotFound;
    for id in candidates {
        match fetch_netease_song(base, id, with_trans, net_counter) {
            Ok(doc) if doc.synced => return Ok(doc),
            Ok(doc) => {
                if plain.is_none() {
                    plain = Some(doc);
                }
            }
            Err(FetchError::NotFound) => {}
            Err(e) => failure = e,
        }
    }
    plain.ok_or(failure)
}

pub(crate) fn decode_html_entities_basic(raw: &str) -> String {
    raw.replace("&apos;", "'")
        .replace("&#39;", "'")
        .replace("&#38;apos;", "'")
        .replace("&quot;", "\"")
        .replace("&#34;", "\"")
        .replace("&lt;", "<")
        .replace("&gt;", ">")
        .replace("&amp;", "&")
}

pub(crate) fn decode_base64_utf8(b64: &str) -> Option<String> {
    use base64::Engine;
    let trimmed: String = b64.chars().filter(|c| !c.is_whitespace()).collect();
    if trimmed.is_empty() {
        return None;
    }
    let bytes = base64::engine::general_purpose::STANDARD
        .decode(trimmed)
        .ok()?;
    String::from_utf8(bytes).ok()
}

pub(crate) fn fetch_qqmusic(
    base: &str,
    track: &str,
    artist: &str,
    duration: f64,
    with_trans: bool,
    net_counter: &AtomicU64,
) -> Result<LyricsDoc, FetchError> {
    let (qt, qa) = search_terms(track, artist);
    let query = urlencode(&format!("{qt} {qa}"));
    let res = request_json(
        &format!("{base}/soso/fcgi-bin/client_search_cp?w={query}&format=json&p=1&n=16"),
        "https://y.qq.com/",
        true,
        net_counter,
    )?;
    if res["code"].as_i64() != Some(0) {
        return Err(FetchError::Unavailable("QQ 音乐搜索未成功".into()));
    }
    let items = res
        .pointer("/data/song/list")
        .and_then(|v| v.as_array())
        .ok_or_else(|| FetchError::InvalidResponse("QQ 音乐未返回歌曲列表".into()))?;

    let normalized_items: Vec<serde_json::Value> = items
        .iter()
        .enumerate()
        .map(|(i, item)| {
            serde_json::json!({
                "id": i,
                "name": decode_html_entities_basic(item["songname"].as_str().unwrap_or_default()),
                "artists": item["singer"],
                "duration": item["interval"].as_f64().unwrap_or_default() * 1000.0,
            })
        })
        .collect();
    let mids: Vec<String> = netease_candidates(&normalized_items, track, artist, duration)
        .into_iter()
        .filter_map(|i| {
            items[i as usize]["songmid"]
                .as_str()
                .filter(|mid| !mid.is_empty() && mid.bytes().all(|b| b.is_ascii_alphanumeric()))
                .map(str::to_owned)
        })
        .collect();

    let mut plain = None;
    let mut failure = FetchError::NotFound;
    for mid in mids {
        // 1. 优先调用新版 `u.y.qq.com/cgi-bin/musicu.fcg` Base64 接口
        let payload = serde_json::json!({
            "comm": { "ct": 24, "cv": 0 },
            "lyric": {
                "module": "music.musichallSong.PlayLyricInfo",
                "method": "GetPlayLyricInfo",
                "param": { "songMID": mid }
            }
        });
        let musicu_url = format!(
            "https://u.y.qq.com/cgi-bin/musicu.fcg?data={}",
            urlencode(&payload.to_string())
        );
        if let Ok(mres) = request_json(&musicu_url, "https://y.qq.com/", true, net_counter) {
            if mres["code"].as_i64() == Some(0) && mres["lyric"]["code"].as_i64() == Some(0) {
                if let Some(b64_lrc) = mres.pointer("/lyric/data/lyric").and_then(|v| v.as_str()) {
                    if let Some(decoded_lrc) = decode_base64_utf8(b64_lrc) {
                        let clean = decode_html_entities_basic(&decoded_lrc);
                        if !clean.trim().is_empty() {
                            let mut doc = lyrics_from_text(&clean);
                            doc.source_label = "QQ 音乐".into();
                            if with_trans {
                                if let Some(b64_tr) =
                                    mres.pointer("/lyric/data/trans").and_then(|v| v.as_str())
                                {
                                    if let Some(tr_txt) = decode_base64_utf8(b64_tr) {
                                        attach_translation(
                                            &mut doc,
                                            &decode_html_entities_basic(&tr_txt),
                                        );
                                    }
                                }
                            }
                            if doc.synced {
                                return Ok(doc);
                            }
                            if plain.is_none() && !doc.lines.is_empty() {
                                plain = Some(doc);
                            }
                        }
                    }
                }
            }
        }

        // 2. 传统接口兜底
        let res = match request_json(
            &format!("{base}/lyric/fcgi-bin/fcg_query_lyric_new.fcg?songmid={mid}&format=json&nobase64=1"),
            "https://y.qq.com/",
            true,
            net_counter,
        ) {
            Ok(v) => v,
            Err(e) => {
                failure = e;
                continue;
            }
        };
        if res["code"].as_i64() != Some(0) {
            failure = FetchError::Unavailable("QQ 音乐取词未成功".into());
            continue;
        }
        if let Some(raw) = res["lyric"].as_str().filter(|r| !r.trim().is_empty()) {
            let mut doc = lyrics_from_text(&decode_html_entities_basic(raw));
            doc.source_label = "QQ 音乐".into();
            if with_trans {
                if let Some(tr) = res["trans"].as_str() {
                    attach_translation(&mut doc, &decode_html_entities_basic(tr));
                }
            }
            if doc.synced {
                return Ok(doc);
            }
            if plain.is_none() {
                plain = Some(doc);
            }
        }
    }
    plain.ok_or(failure)
}

/// 在线检索酷狗 LRC 同步歌词（严格校验歌名、歌手集合与时长）。
pub(crate) fn fetch_kugou_online(
    track: &str,
    artist: &str,
    duration: f64,
    net_counter: &AtomicU64,
) -> Result<LyricsDoc, FetchError> {
    let identity = song_identity(track, artist);
    if identity.0.is_empty() || identity.1.is_empty() {
        return Err(FetchError::IncompleteMetadata);
    }
    let (qt, qa) = search_terms(track, artist);
    let keyword = urlencode(&format!("{qa} - {qt}"));
    let dur_param = if duration > 0.0 {
        format!("{}", (duration * 1000.0).round() as u64)
    } else {
        String::new()
    };
    let search_url = format!(
        "https://krcs.kugou.com/search?ver=1&man=yes&client=mobi&keyword={keyword}&duration={dur_param}&hash="
    );
    let res = request_json(&search_url, "", false, net_counter)?;
    let candidates = res
        .get("candidates")
        .and_then(|v| v.as_array())
        .ok_or(FetchError::NotFound)?;

    let mut scored_cands: Vec<(usize, (u8, bool, f64))> = candidates
        .iter()
        .enumerate()
        .filter_map(|(idx, cand)| {
            let song = cand.get("song").and_then(|v| v.as_str()).unwrap_or_default();
            let singer = cand.get("singer").and_then(|v| v.as_str()).unwrap_or_default();
            let cand_dur = cand
                .get("duration")
                .and_then(|v| v.as_f64())
                .unwrap_or_default()
                / 1000.0;
            score_lyric_candidate(track, artist, song, singer, duration, cand_dur)
                .map(|rank| (idx, rank))
        })
        .collect();
    if let Some(best_tier) = scored_cands.iter().map(|c| c.1 .0).min() {
        if best_tier == 0 {
            scored_cands.retain(|c| c.1 .0 == 0);
        }
    }
    scored_cands.sort_by(|a, b| a.1 .0.cmp(&b.1 .0).then(a.1 .1.cmp(&b.1 .1)).then(a.1 .2.total_cmp(&b.1 .2)));

    let mut plain = None;
    for (idx, _) in scored_cands.into_iter().take(4) {
        let cand = &candidates[idx];
        let Some(id) = cand
            .get("id")
            .and_then(|v| v.as_str().map(str::to_owned).or_else(|| v.as_u64().map(|n| n.to_string())))
            .filter(|s| !s.is_empty() && s.bytes().all(|b| b.is_ascii_digit()))
        else {
            continue;
        };
        let Some(accesskey) = cand
            .get("accesskey")
            .and_then(|v| v.as_str())
            .filter(|k| (16..=64).contains(&k.len()) && k.bytes().all(|b| b.is_ascii_hexdigit()))
        else {
            continue;
        };
        let dl_url = format!(
            "https://lyrics.kugou.com/download?ver=1&client=pc&id={id}&accesskey={accesskey}&fmt=lrc&charset=utf8"
        );
        let Ok(dl) = request_json(&dl_url, "", false, net_counter) else {
            continue;
        };
        let Some(content_b64) = dl.get("content").and_then(|v| v.as_str()) else {
            continue;
        };
        let Some(decoded) = decode_base64_utf8(content_b64) else {
            continue;
        };
        let mut doc = lyrics_from_text(&decoded);
        doc.source_label = "酷狗音乐".into();
        if doc.synced {
            return Ok(doc);
        }
        if plain.is_none() && !doc.lines.is_empty() {
            plain = Some(doc);
        }
    }
    plain.ok_or(FetchError::NotFound)
}

pub(crate) fn select_lrclib_candidates<'a>(
    items: &'a [serde_json::Value],
    track: &str,
    artist: &str,
    duration: f64,
) -> Vec<(&'a serde_json::Value, u8, f64)> {
    let mut scored: Vec<(&'a serde_json::Value, u8, f64)> = items
        .iter()
        .filter_map(|it| {
            let name = it.get("trackName").and_then(|v| v.as_str()).unwrap_or_default();
            let singer = it.get("artistName").and_then(|v| v.as_str()).unwrap_or_default();
            let d = it.get("duration").and_then(|v| v.as_f64()).unwrap_or(0.0);
            score_lyric_candidate(track, artist, name, singer, duration, d)
                .map(|(tier, _, score)| (it, tier, score))
        })
        .collect();
    if let Some(best_tier) = scored.iter().map(|c| c.1).min() {
        if best_tier == 0 {
            scored.retain(|c| c.1 == 0);
        }
    }
    scored
}

fn fetch_lrclib(
    base: &str,
    track: &str,
    artist: &str,
    duration: f64,
    net_counter: &AtomicU64,
) -> Result<LyricsDoc, FetchError> {
    let identity = song_identity(track, artist);
    if identity.0.is_empty() || identity.1.is_empty() {
        return Err(FetchError::IncompleteMetadata);
    }
    let (qt, qa) = search_terms(track, artist);
    let url = format!(
        "{base}/api/search?track_name={}&artist_name={}",
        urlencode(&qt),
        urlencode(&qa)
    );
    let arr = request_json(&url, base, false, net_counter)?;
    let items = arr
        .as_array()
        .ok_or_else(|| FetchError::InvalidResponse("预期歌词列表".into()))?;
    let mut synced: Option<(LyricsDoc, (bool, u8, f64))> = None;
    let mut plain: Option<(LyricsDoc, (u8, f64))> = None;
    for (it, tier, score) in select_lrclib_candidates(items, track, artist, duration) {
        if it.get("instrumental").and_then(|v| v.as_bool()) == Some(true) {
            let doc = LyricsDoc {
                lines: Vec::new(),
                line_words: Vec::new(),
                synced: true,
                instrumental: true,
                source_label: "LRCLIB".into(),
            };
            let rank = (false, tier, score);
            if synced.as_ref().is_none_or(|(_, s)| rank < *s) {
                synced = Some((doc, rank));
            }
            continue;
        }
        if let Some(raw) = it.get("syncedLyrics").and_then(|v| v.as_str()) {
            let mut doc = parse_lrc(raw);
            doc.source_label = "LRCLIB".into();
            let rank = (romanized(track, &doc), tier, score);
            if !doc.lines.is_empty() && synced.as_ref().is_none_or(|(_, s)| rank < *s) {
                synced = Some((doc, rank));
            }
        }
        if let Some(raw) = it
            .get("plainLyrics")
            .and_then(|v| v.as_str())
            .filter(|s| !s.trim().is_empty())
        {
            let p_rank = (tier, score);
            if plain.as_ref().is_none_or(|(_, s)| p_rank < *s) {
                let mut doc = parse_plain(raw);
                doc.source_label = "LRCLIB".into();
                plain = Some((doc, p_rank));
            }
        }
    }
    synced
        .map(|(d, _)| d)
        .or(plain.map(|(d, _)| d))
        .ok_or(FetchError::NotFound)
}

pub(crate) fn fetch_online_detail_with(
    track: &str,
    artist: &str,
    duration_secs: f64,
    with_trans: bool,
    skip_netease: bool,
    net_counter: &AtomicU64,
) -> (Result<LyricsDoc, FetchError>, bool) {
    let mut plain = None;
    let mut transliterated = None;
    let mut failure = None;

    let netease = if skip_netease {
        Err(FetchError::NotFound)
    } else {
        fetch_netease("https://music.163.com", track, artist, duration_secs, with_trans, net_counter)
    };
    let qq = if matches!(&netease, Ok(d) if d.synced && !romanized(track, d)) {
        Err(FetchError::NotFound)
    } else {
        fetch_qqmusic("https://c.y.qq.com", track, artist, duration_secs, with_trans, net_counter)
    };
    let kugou = if matches!(&netease, Ok(d) if d.synced && !romanized(track, d))
        || matches!(&qq, Ok(d) if d.synced && !romanized(track, d))
    {
        Err(FetchError::NotFound)
    } else {
        fetch_kugou_online(track, artist, duration_secs, net_counter)
    };
    let lrclib = if matches!(&netease, Ok(d) if d.synced && !romanized(track, d))
        || matches!(&qq, Ok(d) if d.synced && !romanized(track, d))
        || matches!(&kugou, Ok(d) if d.synced && !romanized(track, d))
    {
        Err(FetchError::NotFound)
    } else {
        fetch_lrclib("https://lrclib.net", track, artist, duration_secs, net_counter)
    };

    for res in [netease, qq, kugou, lrclib] {
        let roman = res
            .as_ref()
            .is_ok_and(|d| d.synced && romanized(track, d));
        match res {
            Ok(doc) if roman => {
                if transliterated.is_none() {
                    transliterated = Some(doc);
                }
            }
            Ok(doc) if doc.synced => return (Ok(doc), failure.is_some()),
            Ok(doc) => {
                if plain.is_none() {
                    plain = Some(doc);
                }
            }
            Err(FetchError::NotFound) => {}
            Err(err) => {
                if failure.is_none() {
                    failure = Some(err);
                }
            }
        }
    }

    let failed = failure.is_some();
    if let Some(doc) = transliterated {
        return (Ok(doc), failed);
    }
    let out = match (plain, failure) {
        (Some(doc), _) => Ok(doc),
        (None, Some(err)) => Err(err),
        (None, None) => Err(FetchError::NotFound),
    };
    (out, failed)
}
