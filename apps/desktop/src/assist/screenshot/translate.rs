//! 屏幕原位与划词翻译引擎（`文/A`）：零安装包体积膨胀，支持「按需本地 Bergamot 离线英译中 + 小兜已配 AI 渠道 + 免配置轻量在线翻译 + 断网本地离线终极兜底」。
//!
//! 工作流程：
//! 1. 先执行 `ocr_win::recognize_rgba_offline` 获取带物理像素坐标的文本行，并聚类为连贯段落 `OcrParagraphBlock`；
//! 2. 若开启「优先本地离线翻译」且目标为简体中文、文本适合 En->Zh，优先调用本地按需下载的 Bergamot 离线引擎；
//! 3. 否则依次尝试用户在小兜「AI 账号与额度」中已配置的 API Key 渠道（单次 JSON 数组批量翻译）与免配置轻量 HTTPS 在线翻译；
//! 4. 若在线渠道失败且磁盘已安装本地离线模型（目标为简体中文且适合 En->Zh），自动回退至本地离线翻译兜底；
//! 5. 输出与各段落包围盒一一对应的 [`TranslatedPaintBlock`]，在遮罩窗内原位覆盖展示并可直接复制/贴图/保存。

use super::canvas::TranslatedPaintBlock;
use super::ocr_win::{recognize_rgba_offline, OcrParagraphBlock, OcrResultData};
use crate::assist::ai_quota::{load_ai_secret, AiAccount, AiProvider, AiQuotaConfig, AiRegion};
use crate::assist::offline_translate;
use image::RgbaImage;
use pawkit_core::net::system_proxy_url;
use serde::{Deserialize, Serialize};
use std::io::Read;
use std::time::Duration;

const MAX_TRANSLATE_RESP_BYTES: u64 = 256 * 1024;

/// 屏幕翻译目标语言。
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum TranslateTargetLang {
    #[default]
    ZhCn,
    En,
    Ja,
    Ko,
}

impl TranslateTargetLang {
    pub const ALL: [Self; 4] = [Self::ZhCn, Self::En, Self::Ja, Self::Ko];

    pub const fn label(self) -> &'static str {
        match self {
            Self::ZhCn => "简体中文",
            Self::En => "English",
            Self::Ja => "日本語",
            Self::Ko => "한국어",
        }
    }

    pub const fn short_label(self) -> &'static str {
        match self {
            Self::ZhCn => "中",
            Self::En => "EN",
            Self::Ja => "日",
            Self::Ko => "韩",
        }
    }

    pub const fn code(self) -> &'static str {
        match self {
            Self::ZhCn => "zh-CN",
            Self::En => "en",
            Self::Ja => "ja",
            Self::Ko => "ko",
        }
    }

    pub const fn prompt_name(self) -> &'static str {
        match self {
            Self::ZhCn => "Simplified Chinese (简体中文)",
            Self::En => "English",
            Self::Ja => "Japanese (日本語)",
            Self::Ko => "Korean (한국어)",
        }
    }
}

/// 单次原位屏幕翻译完成数据包。
#[derive(Clone, Debug)]
pub struct ScreenTranslationOutput {
    pub ocr: OcrResultData,
    pub blocks: Vec<TranslatedPaintBlock>,
    pub full_translated: String,
    pub engine_label: String,
}

/// 一步执行「选区离线 OCR -> 段落聚类 -> 批量翻译 -> 原位排版块生成」（向下兼容默认在线路由）。
pub fn recognize_and_translate_rgba(
    image: &RgbaImage,
    target_lang: TranslateTargetLang,
    ai_config: &AiQuotaConfig,
) -> Result<ScreenTranslationOutput, String> {
    recognize_and_translate_rgba_with_opts(image, target_lang, ai_config, false, "")
}

/// 一步执行「选区离线 OCR -> 段落聚类 -> 批量翻译 -> 原位排版块生成」，支持配置本地离线优先与自定义模型目录。
pub fn recognize_and_translate_rgba_with_opts(
    image: &RgbaImage,
    target_lang: TranslateTargetLang,
    ai_config: &AiQuotaConfig,
    prefer_offline: bool,
    offline_model_dir: &str,
) -> Result<ScreenTranslationOutput, String> {
    let ocr = recognize_rgba_offline(image)?;
    if ocr.paragraphs.is_empty() || ocr.full_text.trim().is_empty() {
        return Err("选区内未识别到可翻译的文字".into());
    }
    translate_ocr_paragraphs_with_opts(
        ocr,
        target_lang,
        ai_config,
        prefer_offline,
        offline_model_dir,
    )
}

/// 对已有 OCR 结果的段落列表执行批量翻译（向下兼容默认在线路由）。
pub fn translate_ocr_paragraphs(
    ocr: OcrResultData,
    target_lang: TranslateTargetLang,
    ai_config: &AiQuotaConfig,
) -> Result<ScreenTranslationOutput, String> {
    translate_ocr_paragraphs_with_opts(ocr, target_lang, ai_config, false, "")
}

/// 对已有 OCR 结果的段落列表执行批量翻译，支持本地离线优先与自定义模型目录。
pub fn translate_ocr_paragraphs_with_opts(
    ocr: OcrResultData,
    target_lang: TranslateTargetLang,
    ai_config: &AiQuotaConfig,
    prefer_offline: bool,
    offline_model_dir: &str,
) -> Result<ScreenTranslationOutput, String> {
    let sources: Vec<String> = ocr.paragraphs.iter().map(|p| p.text.clone()).collect();
    if sources.is_empty() {
        return Err("选区内未识别到可翻译的文字".into());
    }

    let (translated_list, engine_label) = translate_batch(
        &sources,
        target_lang,
        ai_config,
        prefer_offline,
        offline_model_dir,
    )?;

    let blocks = zip_paragraphs_with_translations(&ocr.paragraphs, &translated_list);
    let full_translated = blocks
        .iter()
        .map(|b| b.translated_text.as_str())
        .collect::<Vec<_>>()
        .join("\n");

    Ok(ScreenTranslationOutput {
        ocr,
        blocks,
        full_translated,
        engine_label,
    })
}

/// 对纯文本（划词翻译、上下文胶囊等）执行统一多引擎路由翻译，返回 `(译文, 引擎标签)`。
pub fn translate_plain_text(
    text: &str,
    target_lang: TranslateTargetLang,
    ai_config: &AiQuotaConfig,
    prefer_offline: bool,
    offline_model_dir: &str,
) -> Result<(String, String), String> {
    let trimmed = text.trim();
    if trimmed.is_empty() {
        return Err("待翻译文本为空".into());
    }

    if !trimmed.contains('\n') {
        let sources = [trimmed.to_string()];
        let (translated, label) = translate_batch(
            &sources,
            target_lang,
            ai_config,
            prefer_offline,
            offline_model_dir,
        )?;
        let out = translated
            .into_iter()
            .next()
            .map(|s| s.trim().to_string())
            .filter(|s| !s.is_empty())
            .unwrap_or_else(|| trimmed.to_string());
        return Ok((out, label));
    }

    let lines: Vec<String> = trimmed.lines().map(|l| l.trim().to_string()).collect();
    if lines.len() <= 12 {
        let non_empty_indices: Vec<usize> = lines
            .iter()
            .enumerate()
            .filter_map(|(i, l)| (!l.is_empty()).then_some(i))
            .collect();
        let sources: Vec<String> = non_empty_indices
            .iter()
            .map(|&i| lines[i].clone())
            .collect();
        if sources.is_empty() {
            return Err("待翻译文本为空".into());
        }
        let (translated, label) = translate_batch(
            &sources,
            target_lang,
            ai_config,
            prefer_offline,
            offline_model_dir,
        )?;
        let mut merged = lines;
        for (slot_idx, orig_idx) in non_empty_indices.into_iter().enumerate() {
            if let Some(tr) = translated
                .get(slot_idx)
                .map(|s| s.trim())
                .filter(|s| !s.is_empty())
            {
                merged[orig_idx] = tr.to_string();
            }
        }
        return Ok((merged.join("\n"), label));
    }

    // 超长多行文本按空行分自然段（超过 12 段则整段送译，避免触发过多在线请求）。
    let mut paragraphs: Vec<String> = Vec::new();
    let mut cur = Vec::new();
    for line in &lines {
        if line.is_empty() {
            if !cur.is_empty() {
                paragraphs.push(cur.join("\n"));
                cur.clear();
            }
        } else {
            cur.push(line.as_str());
        }
    }
    if !cur.is_empty() {
        paragraphs.push(cur.join("\n"));
    }

    if paragraphs.len() <= 1 || paragraphs.len() > 12 {
        let sources = [trimmed.to_string()];
        let (translated, label) = translate_batch(
            &sources,
            target_lang,
            ai_config,
            prefer_offline,
            offline_model_dir,
        )?;
        let out = translated
            .into_iter()
            .next()
            .map(|s| s.trim().to_string())
            .filter(|s| !s.is_empty())
            .unwrap_or_else(|| trimmed.to_string());
        return Ok((out, label));
    }

    let (translated, label) = translate_batch(
        &paragraphs,
        target_lang,
        ai_config,
        prefer_offline,
        offline_model_dir,
    )?;
    let out = paragraphs
        .iter()
        .enumerate()
        .map(|(i, orig)| {
            translated
                .get(i)
                .map(|s| s.trim())
                .filter(|s| !s.is_empty())
                .unwrap_or(orig.as_str())
        })
        .collect::<Vec<_>>()
        .join("\n\n");
    Ok((out, label))
}

fn translate_batch(
    sources: &[String],
    target_lang: TranslateTargetLang,
    ai_config: &AiQuotaConfig,
    prefer_offline: bool,
    offline_model_dir: &str,
) -> Result<(Vec<String>, String), String> {
    let can_use_offline_enzh = target_lang == TranslateTargetLang::ZhCn
        && offline_translate::looks_english_suitable_for_enzh(sources);
    let mut tried_offline = false;

    // 1. 若用户开启本地离线优先且为适合 En->Zh 的英文文本，优先使用零网络 Bergamot 引擎
    if prefer_offline && can_use_offline_enzh {
        tried_offline = true;
        if let Ok(items) = offline_translate::translate_en_to_zh(sources, offline_model_dir) {
            return Ok((items, "本地离线翻译 · Bergamot".to_string()));
        }
    }

    // 2. 小兜已配置的 AI 账号渠道（支持任意语种，上下文最连贯）
    if let Some((items, label)) = try_translate_via_pawkit_ai(sources, target_lang, ai_config) {
        return Ok((items, label));
    }

    // 3. 免配置轻量在线翻译
    match translate_via_lightweight_web(sources, target_lang) {
        Ok(items) => Ok((items, "轻量在线翻译".to_string())),
        Err(online_err) => {
            // 4. 终极离线兜底：即便未开启 prefer_offline，只要本地已安装模型且在线失败，仍自动尝试本地 En->Zh
            if !tried_offline && can_use_offline_enzh {
                let resolved = offline_translate::resolve_model_dir(offline_model_dir);
                if offline_translate::is_model_installed(&resolved) {
                    if let Ok(items) =
                        offline_translate::translate_en_to_zh(sources, offline_model_dir)
                    {
                        return Ok((items, "本地离线翻译 · Bergamot".to_string()));
                    }
                }
            }
            Err(online_err)
        }
    }
}

fn zip_paragraphs_with_translations(
    paragraphs: &[OcrParagraphBlock],
    translations: &[String],
) -> Vec<TranslatedPaintBlock> {
    paragraphs
        .iter()
        .enumerate()
        .map(|(idx, p)| {
            let text = translations
                .get(idx)
                .map(|s| s.trim())
                .filter(|s| !s.is_empty())
                .unwrap_or(p.text.as_str())
                .to_string();
            TranslatedPaintBlock {
                left: p.left,
                top: p.top,
                right: p.right,
                bottom: p.bottom,
                translated_text: text,
            }
        })
        .collect()
}

struct AiChatEndpoint {
    url: String,
    model: &'static str,
    api_key: String,
    label: String,
    domestic_first: bool,
}

fn resolve_configured_ai_endpoints(ai_config: &AiQuotaConfig) -> Vec<AiChatEndpoint> {
    let mut ordered_accounts: Vec<&AiAccount> = ai_config
        .accounts
        .iter()
        .filter(|a| a.enabled)
        .collect();

    // 用户当前在 AI 面板选中的主账号排第一优先
    if !ai_config.selected_account_id.is_empty() {
        ordered_accounts.sort_by_key(|a| {
            if a.id == ai_config.selected_account_id {
                0usize
            } else {
                1usize
            }
        });
    }

    let mut out = Vec::new();
    for acc in ordered_accounts {
        let slot = if acc.secret_slot.trim().is_empty() {
            acc.id.as_str()
        } else {
            acc.secret_slot.as_str()
        };
        let Some(secret) = load_ai_secret(slot).filter(|s| !s.trim().is_empty()) else {
            continue;
        };
        let ep = match acc.provider {
            AiProvider::DeepSeek => Some(AiChatEndpoint {
                url: "https://api.deepseek.com/chat/completions".into(),
                model: "deepseek-chat",
                api_key: secret,
                label: format!("AI · {}", acc.display_name()),
                domestic_first: true,
            }),
            AiProvider::Glm => {
                let url = if acc.region == AiRegion::Global {
                    "https://api.z.ai/api/paas/v4/chat/completions"
                } else {
                    "https://open.bigmodel.cn/api/paas/v4/chat/completions"
                };
                Some(AiChatEndpoint {
                    url: url.into(),
                    model: "glm-4-flash",
                    api_key: secret,
                    label: format!("AI · {}", acc.display_name()),
                    domestic_first: acc.region == AiRegion::Cn,
                })
            }
            AiProvider::Moonshot => {
                let url = if acc.region == AiRegion::Global {
                    "https://api.moonshot.ai/v1/chat/completions"
                } else {
                    "https://api.moonshot.cn/v1/chat/completions"
                };
                Some(AiChatEndpoint {
                    url: url.into(),
                    model: "moonshot-v1-8k",
                    api_key: secret,
                    label: format!("AI · {}", acc.display_name()),
                    domestic_first: acc.region == AiRegion::Cn,
                })
            }
            AiProvider::OpenRouter => Some(AiChatEndpoint {
                url: "https://openrouter.ai/api/v1/chat/completions".into(),
                model: "openai/gpt-4o-mini",
                api_key: secret,
                label: format!("AI · {}", acc.display_name()),
                domestic_first: false,
            }),
            AiProvider::MiniMax => {
                let url = if acc.region == AiRegion::Global {
                    "https://api.minimaxi.chat/v1/text/chatcompletion_v2"
                } else {
                    "https://api.minimax.chat/v1/text/chatcompletion_v2"
                };
                Some(AiChatEndpoint {
                    url: url.into(),
                    model: "MiniMax-Text-01",
                    api_key: secret,
                    label: format!("AI · {}", acc.display_name()),
                    domestic_first: acc.region == AiRegion::Cn,
                })
            }
            AiProvider::Relay => {
                let base = acc.site_url.trim().trim_end_matches('/');
                if base.starts_with("https://") || (acc.allow_http && base.starts_with("http://")) {
                    Some(AiChatEndpoint {
                        url: format!("{base}/v1/chat/completions"),
                        model: "gpt-4o-mini",
                        api_key: secret,
                        label: format!("AI · {}", acc.display_name()),
                        domestic_first: base.contains(".cn"),
                    })
                } else {
                    None
                }
            }
            _ => None,
        };
        if let Some(endpoint) = ep {
            out.push(endpoint);
        }
    }
    out
}

fn try_translate_via_pawkit_ai(
    sources: &[String],
    target_lang: TranslateTargetLang,
    ai_config: &AiQuotaConfig,
) -> Option<(Vec<String>, String)> {
    let endpoints = resolve_configured_ai_endpoints(ai_config);
    if endpoints.is_empty() {
        return None;
    }

    let input_json = serde_json::to_string(sources).ok()?;
    let sys_prompt = format!(
        "You are a concise UI & document screen translator. Translate each string in the user's JSON array into {}. Return ONLY a valid JSON array of strings with the exact same number of elements ({}), preserving order, technical identifiers, and numbers. Do not add markdown fences or explanations.",
        target_lang.prompt_name(),
        sources.len()
    );

    for ep in endpoints {
        let payload = serde_json::json!({
            "model": ep.model,
            "temperature": 0.1,
            "messages": [
                { "role": "system", "content": sys_prompt },
                { "role": "user", "content": input_json }
            ]
        });
        for agent in build_http_agents(ep.domestic_first) {
            let resp = agent
                .post(&ep.url)
                .set("Authorization", &format!("Bearer {}", ep.api_key))
                .set("Content-Type", "application/json")
                .send_string(&payload.to_string());
            let Ok(ok_resp) = resp else {
                continue;
            };
            let mut body = String::new();
            if ok_resp
                .into_reader()
                .take(MAX_TRANSLATE_RESP_BYTES)
                .read_to_string(&mut body)
                .is_err()
            {
                continue;
            }
            if let Some(parsed) = parse_openai_chat_json_array(&body, sources.len()) {
                return Some((parsed, ep.label));
            }
        }
    }
    None
}

/// 解析大模型返回的 `choices[0].message.content` 中的 JSON 字符串数组（兼容剥离 ```json 代码围栏）。
pub fn parse_openai_chat_json_array(raw_http_body: &str, expected_len: usize) -> Option<Vec<String>> {
    let root: serde_json::Value = serde_json::from_str(raw_http_body).ok()?;
    let content = root
        .get("choices")?
        .get(0)?
        .get("message")?
        .get("content")?
        .as_str()?
        .trim();

    parse_json_string_array_lenient(content, expected_len)
}

pub fn parse_json_string_array_lenient(content: &str, expected_len: usize) -> Option<Vec<String>> {
    let trimmed = content.trim();
    let start = trimmed.find('[')?;
    let end = trimmed.rfind(']')?;
    if end < start {
        return None;
    }
    let slice = &trimmed[start..=end];
    let arr: Vec<String> = serde_json::from_str(slice).ok()?;
    (arr.len() == expected_len).then_some(arr)
}

const PARA_SEP: &str = "\n[[PAW_SEP]]\n";

fn translate_via_lightweight_web(
    sources: &[String],
    target_lang: TranslateTargetLang,
) -> Result<Vec<String>, String> {
    // 合并为单次或小批请求以降低多段延迟
    let joined = sources.join(PARA_SEP);
    if joined.len() <= 3600 {
        if let Ok(translated_all) = fetch_single_web_translation(&joined, target_lang) {
            let parts: Vec<String> = translated_all
                .split("[[PAW_SEP]]")
                .map(|s| s.trim().to_string())
                .collect();
            if parts.len() == sources.len() {
                return Ok(parts);
            }
        }
    }

    let mut out = Vec::with_capacity(sources.len());
    for src in sources {
        let tr = fetch_single_web_translation(src, target_lang)?;
        out.push(tr);
    }
    Ok(out)
}

fn fetch_single_web_translation(
    text: &str,
    target_lang: TranslateTargetLang,
) -> Result<String, String> {
    let trimmed = text.trim();
    if trimmed.is_empty() {
        return Ok(String::new());
    }
    let encoded_q = percent_encode_query(trimmed);
    let tl = target_lang.code();

    // 1. 首选免配置高速端点（支持自动语种检测与长句分段返回）
    let gtx_url = format!(
        "https://translate.googleapis.com/translate_a/single?client=gtx&sl=auto&tl={tl}&dt=t&q={encoded_q}"
    );
    for agent in build_http_agents(false) {
        if let Ok(resp) = agent
            .get(&gtx_url)
            .set("User-Agent", "Mozilla/5.0")
            .call()
        {
            let mut body = String::new();
            if resp
                .into_reader()
                .take(MAX_TRANSLATE_RESP_BYTES)
                .read_to_string(&mut body)
                .is_ok()
            {
                if let Some(parsed) = parse_gtx_translation_body(&body) {
                    return Ok(parsed);
                }
            }
        }
    }

    // 2. 二级兜底（国内直连友好的 MyMemory 免密钥公共翻译接口）
    let pair_src = if trimmed.chars().any(super::ocr_win::is_cjk_no_space_char) {
        "zh-CN"
    } else {
        "en"
    };
    if pair_src != tl {
        let mm_url = format!(
            "https://api.mymemory.translated.net/get?q={encoded_q}&langpair={pair_src}|{tl}"
        );
        for agent in build_http_agents(true) {
            if let Ok(resp) = agent.get(&mm_url).call() {
                let mut body = String::new();
                if resp
                    .into_reader()
                    .take(MAX_TRANSLATE_RESP_BYTES)
                    .read_to_string(&mut body)
                    .is_ok()
                {
                    if let Ok(val) = serde_json::from_str::<serde_json::Value>(&body) {
                        if let Some(t) = val
                            .get("responseData")
                            .and_then(|d| d.get("translatedText"))
                            .and_then(|s| s.as_str())
                            .map(str::trim)
                            .filter(|s| !s.is_empty())
                        {
                            return Ok(t.to_string());
                        }
                    }
                }
            }
        }
    }

    Err("翻译请求超时或网络不可达，可在「AI 账号与额度」接入任意 AI Key 获得更稳体验".into())
}

pub fn parse_gtx_translation_body(body: &str) -> Option<String> {
    let val: serde_json::Value = serde_json::from_str(body).ok()?;
    let sentences = val.get(0)?.as_array()?;
    let mut out = String::new();
    for seg in sentences {
        if let Some(piece) = seg.get(0).and_then(|v| v.as_str()) {
            out.push_str(piece);
        }
    }
    let trimmed = out.trim();
    (!trimmed.is_empty()).then(|| trimmed.to_string())
}

fn percent_encode_query(input: &str) -> String {
    let mut out = String::with_capacity(input.len() * 3);
    for b in input.as_bytes() {
        if b.is_ascii_alphanumeric() || matches!(*b, b'-' | b'_' | b'.' | b'~') {
            out.push(*b as char);
        } else {
            out.push_str(&format!("%{:02X}", b));
        }
    }
    out
}

fn build_http_agents(domestic_direct_first: bool) -> Vec<ureq::Agent> {
    let make_direct = || {
        ureq::AgentBuilder::new()
            .redirects(0)
            .timeout_connect(Duration::from_secs(4))
            .timeout_read(Duration::from_secs(10))
            .timeout_write(Duration::from_secs(4))
            .timeout(Duration::from_secs(14))
            .build()
    };

    let proxy_agent = system_proxy_url()
        .and_then(|u| ureq::Proxy::new(&u).ok())
        .map(|proxy| {
            ureq::AgentBuilder::new()
                .redirects(0)
                .timeout_connect(Duration::from_secs(4))
                .timeout_read(Duration::from_secs(10))
                .timeout_write(Duration::from_secs(4))
                .timeout(Duration::from_secs(14))
                .proxy(proxy)
                .build()
        });

    match (domestic_direct_first, proxy_agent) {
        (true, Some(p)) => vec![make_direct(), p],
        (false, Some(p)) => vec![p, make_direct()],
        (_, None) => vec![make_direct()],
    }
}
