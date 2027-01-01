use ai_llm_kit::{LlmFactory, LlmProvider, LlmService, OpenAICompatible};
use soma_core::config::AppConfig;
/// LLM（大语言模型）服务模块（功能点层共享实现）
///
/// 从 soma-server 迁入，供 `llm.*` 系列功能点与宿主兼容层共同复用：
/// 1. generate_intent - 需求理解（提炼结构化创作参数）
/// 2. generate_script - 根据主题生成短视频脚本
/// 3. generate_storyboard - 分镜脚本 + 视觉提示词
/// 4. generate_narration - 旁白文案（口语化改写）
/// 5. generate_terms - 从脚本中提取视频素材搜索关键词
/// 6. generate_social_metadata - 生成社交媒体发布元数据（标题、描述、标签）
///
/// 配置参数为 `AppConfig`（宿主各自的配置管理负责装载）。
use soma_core::error::SomaError;
use soma_core::models::StoryboardScene;

/// 编译正则表达式，失败时 panic 并给出明确错误信息
macro_rules! regex_or_panic {
    ($pat:expr) => {
        regex::Regex::new($pat).expect(concat!("正则编译失败: ", $pat))
    };
}

lazy_static! {
    static ref RE_THINK: regex::Regex = regex_or_panic!(r"(?s)<think>.*?</think>");
    static ref RE_THINKING: regex::Regex =
        regex_or_panic!(r"(?m)^.{0,5}(思考过程|思维过程|Reasoning|Thinking)[:：]\s*");
    static ref RE_HEADING: regex::Regex = regex_or_panic!(r"(?m)^#{1,6}\s*");
    static ref RE_BOLD: regex::Regex = regex_or_panic!(r"\*\*(.+?)\*\*");
    static ref RE_ITALIC: regex::Regex = regex_or_panic!(r"\*(.+?)\*");
    static ref RE_BLANK: regex::Regex = regex_or_panic!(r"\n{3,}");
    static ref RE_CODE_FENCE_OPEN: regex::Regex = regex_or_panic!(r"(?s)^```[a-zA-Z0-9]*\s*");
    static ref RE_CODE_FENCE_CLOSE: regex::Regex = regex_or_panic!(r"\s*```$");
}

/// 根据主题生成短视频脚本，同时提取素材搜索关键词
///
/// 对应设计文档②文案/剧情生成。一次 LLM 调用同时完成脚本撰写和关键词提取，
/// 避免两次串行调用导致超时。关键词以 JSON 数组形式附在脚本之后。
#[allow(clippy::too_many_arguments)]
pub async fn generate_script(
    provider: &str,
    subject: &str,
    intent: &serde_json::Value,
    language: &str,
    paragraph_number: u32,
    prompt: &str,
    system_prompt: &str,
    conf: &AppConfig,
) -> Result<String, SomaError> {
    let endpoint = resolve_text_model(Some(provider), conf);
    let model_name = endpoint.model.clone();
    let llm = create_llm_endpoint(&endpoint);

    let intent_desc = format!(
        "主题：{}\n风格：{}\n情感基调：{}\n目标受众：{}\n时长建议：{}\n目标平台：{}",
        intent
            .get("theme")
            .and_then(|v| v.as_str())
            .unwrap_or(subject),
        intent.get("style").and_then(|v| v.as_str()).unwrap_or(""),
        intent.get("mood").and_then(|v| v.as_str()).unwrap_or(""),
        intent
            .get("audience")
            .and_then(|v| v.as_str())
            .unwrap_or(""),
        intent
            .get("duration")
            .and_then(|v| v.as_str())
            .unwrap_or("30s"),
        intent
            .get("platform")
            .and_then(|v| v.as_str())
            .unwrap_or(""),
    );

    let sys_msg = if system_prompt.is_empty() {
        let lang_label = if language.is_empty() {
            "中文"
        } else {
            language
        };
        format!(
            "你是一位顶尖短视频脚本作家，擅长创作引人入胜、信息丰富且情感饱满的短视频旁白脚本。\n\n\
             任务：根据创作参数撰写短视频旁白脚本，并为每个段落提取素材搜索关键词。\n\n\
             输出格式（两部分用 ===KEYWORDS=== 分隔）：\n\n\
             第一部分：旁白脚本\n\
             - 按时间线标注 [开始s-结束s] 旁白文本\n\
             - 每段旁白要言之有物，避免空话套话和重复\n\
             - 用生动的语言描述，有画面感和情感共鸣\n\
             - 语句长短交替，有节奏感，适合语音朗读\n\
             - 段落之间自然衔接，逻辑递进\n\
             - 总时长内的内容密度要足够，不要留大段空白\n\n\
             第二部分：搜索关键词\n\
             - 每个段落对应1-2个英文搜索关键词，用于在Pexels/Pixabay搜索视频素材\n\
             - 关键词要简短精准（1-3个英文单词），如：ocean waves、city night、coffee pouring\n\
             - 不要用长句或描述性短语作为关键词\n\
             - 关键词要能搜索到高质量、有视觉冲击力的视频画面\n\
             - 格式：段落1关键词1,段落1关键词2;段落2关键词1,段落2关键词2;...\n\n\
             语言：{}\n段落数：{}\n\
             不要包含格式标记、标题、序号（时间标注除外）",
            lang_label,
            paragraph_number,
        )
    } else {
        system_prompt.to_string()
    };

    let user_msg = if prompt.is_empty() {
        format!("创作参数：\n{}\n\n请撰写脚本并提取关键词：", intent_desc)
    } else {
        format!(
            "{}\n\n创作参数：\n{}\n主题：{}",
            prompt, intent_desc, subject
        )
    };

    let body = serde_json::json!({
        "model": model_name,
        "messages": [
            {"role": "system", "content": sys_msg},
            {"role": "user", "content": user_msg}
        ],
        "temperature": 0.7,
        "max_tokens": 2048,
    });

    let body_value = serde_json_to_tube_value(&body);
    let result = llm
        .chat(&body_value)
        .await
        .map_err(|e| SomaError::Llm(format!("LLM chat failed: {:?}", e)))?;

    let content = extract_content_from_response(&result)?;
    let content = clean_llm_output(&content);
    Ok(content)
}

/// 从视频脚本中提取素材搜索关键词
///
/// 调用 LLM 分析脚本内容，提取适合在素材网站（Pexels、Pixabay 等）搜索视频素材的英文关键词。
/// 使用较低温度（0.3）以保证关键词的准确性和一致性。
///
/// 参数：
/// - `provider`: LLM 提供商名称
/// - `subject`: 视频主题
/// - `script`: 视频脚本内容
/// - `amount`: 需要提取的关键词数量
/// - `conf`: 全局配置引用
///
/// 返回：关键词列表（英文），或 LLM 调用错误
pub async fn generate_terms(
    provider: &str,
    subject: &str,
    script: &str,
    amount: usize,
    conf: &AppConfig,
) -> Result<Vec<String>, SomaError> {
    let endpoint = resolve_text_model(Some(provider), conf);
    let model_name = endpoint.model.clone();
    let llm = create_llm_endpoint(&endpoint);

    let sys_msg = format!(
        "你是一个视频素材搜索关键词提取专家。请从给定的视频脚本中提取{}个最适合搜索视频素材的关键词。\
         要求：\n\
         1. 每个关键词必须是简短的英文词组（1-3个单词），适合在Pexels、Pixabay等素材网站搜索\n\
         2. 关键词要精准、有视觉画面感，能搜到高质量视频素材\n\
         3. 好的关键词示例：ocean waves、sunrise mountain、coffee pouring、city lights night、rain window\n\
         4. 不好的关键词示例：a beautiful ocean scene with waves crashing（太长）、emotion（太抽象）、video（太泛）\n\
         5. 按脚本段落顺序排列，每个段落至少1个关键词\n\
         6. 只输出关键词，用逗号分隔\n\
         7. 不要包含任何解释或编号",
        amount,
    );

    let user_msg = format!("视频主题：{}\n\n视频脚本：\n{}", subject, script);

    let body = serde_json::json!({
        "model": model_name,
        "messages": [
            {"role": "system", "content": sys_msg},
            {"role": "user", "content": user_msg}
        ],
        "temperature": 0.3,
        "max_tokens": 256,
    });

    let body_value = serde_json_to_tube_value(&body);
    let result = llm
        .chat(&body_value)
        .await
        .map_err(|e| SomaError::Llm(format!("LLM terms failed: {:?}", e)))?;

    let content = extract_content_from_response(&result)?;
    let content = clean_llm_output(&content);
    let terms = parse_terms_output(&content, amount);
    Ok(terms)
}

/// 根据视频脚本生成交白文案
///
/// 视频脚本包含场景描述、镜头语言等创作指导，不适合直接用于 TTS 朗读。
/// 此函数将脚本转换为口语化、自然流畅的旁白文案，供 TTS 语音合成使用。
pub async fn generate_narration(
    provider: &str,
    script: &str,
    storyboard: &serde_json::Value,
    style: &str,
    mood: &str,
    language: &str,
    conf: &AppConfig,
) -> Result<String, SomaError> {
    let endpoint = resolve_text_model(Some(provider), conf);
    let model_name = endpoint.model.clone();
    let llm = create_llm_endpoint(&endpoint);

    let storyboard_hint = if let Some(scenes) = storyboard.as_array() {
        if !scenes.is_empty() {
            let scene_narrations: Vec<String> = scenes
                .iter()
                .filter_map(|s| {
                    s.get("narration")
                        .and_then(|n| n.as_str())
                        .map(|n| n.to_string())
                })
                .collect();
            if !scene_narrations.is_empty() {
                format!("\n\n参考分镜中各场景的旁白文本（请在此基础上优化为更自然流畅的口语化旁白）：\n{}", scene_narrations.join("\n"))
            } else {
                String::new()
            }
        } else {
            String::new()
        }
    } else {
        String::new()
    };

    let lang_instruction = if language.is_empty() || language == "zh-CN" {
        "中文"
    } else if language == "en-US" {
        "English"
    } else {
        language
    };

    // Fish-Speech 风格情感标签指令：开启后让 LLM 在旁白中插入 [tag]，
    // 由支持标签的 TTS 引擎（fishspeech）渲染为语气/停顿/情绪；
    // 其他引擎会在合成前自动剥离标签。
    let emotion_tag_instruction = if conf.get_narration_emotion_tags() {
        "\n11. 在合适的语句前插入方括号情感标签来控制语气和情绪，例如 [whisper]（耳语）、\
         [excited]（兴奋）、[pause]（停顿）、[sad]（低落）、[laughing]（轻笑）、\
         [emphasis]（重音）、[sigh]（叹息）、[surprised]（惊讶）\n\
         - 标签必须紧贴它所作用的语句之前\n\
         - 克制使用，全文标签总数不超过段落句子数的一半，每句最多一个\n\
         - 标签之外不要再输出任何其他方括号内容\n"
    } else {
        ""
    };

    let sys_msg = format!(
        "你是一个专业的短视频旁白撰稿人。你的任务是将视频脚本转换为适合语音朗读的旁白文案。\n\n\
         关键要求：\n\
         1. 旁白文案必须是口语化、自然流畅的，像一位专业播音员在娓娓道来\n\
         2. 去掉所有场景描述、镜头指导（如'近景''航拍''推进'等）和视觉术语\n\
         3. 去掉括号内的技术标注、情绪提示等非朗读内容\n\
         4. 保持原文的核心信息和情感表达，用更自然生动的口语方式重新表述\n\
         5. 语句要简短有力，适合TTS语音合成，避免过长复杂句式和书面化表达\n\
         6. 善用短句和停顿制造节奏感，段落之间自然衔接不突兀\n\
         7. 添加适当的语气词和连接词（'然而''不仅如此''想象一下'等），让旁白更有感染力\n\
         8. 每段旁白要有信息增量，避免空洞重复\n\
         9. 风格：{}，情感基调：{}\n\
         10. 语言：{}{}\n\n\
         直接输出旁白文案纯文本，不要加标题、标号或任何解释。",
        style, mood, lang_instruction, emotion_tag_instruction
    );

    let user_msg = format!("视频脚本：\n{}{}", script, storyboard_hint);

    let body = serde_json::json!({
        "model": model_name,
        "messages": [
            {"role": "system", "content": sys_msg},
            {"role": "user", "content": user_msg}
        ],
        "temperature": 0.5,
        "max_tokens": 4096,
    });

    let body_value = serde_json_to_tube_value(&body);
    let result = llm
        .chat(&body_value)
        .await
        .map_err(|e| SomaError::Llm(format!("LLM narration failed: {:?}", e)))?;

    let content = extract_content_from_response(&result)?;
    let narration = clean_llm_output(&content);
    Ok(narration.trim().to_string())
}

/// 广告工厂（adwork）文案草稿生成：模板骨架 + 事实字段 → 一次 LLM 调用出全部段落（设计文档 §5.5）
///
/// 输入：
/// - `facts_json`：事实字段 JSON 对象字符串（产品名/痛点场景/优惠…）
/// - `segments_json`：待填分段数组 JSON `[{"key","label","char_budget"}]`
/// - `forbidden_note`：附加禁令说明（可空）
///
/// 要求 LLM 只输出严格 JSON `{"segments":[{"key","copy"}]}`；
/// 解析与降级重试由调用方（soma-server adwork copy_generate）完成。
pub async fn generate_ad_copies(
    provider: &str,
    facts_json: &str,
    segments_json: &str,
    forbidden_note: &str,
    conf: &AppConfig,
) -> Result<String, SomaError> {
    generate_ad_copies_with_context(
        provider,
        facts_json,
        segments_json,
        forbidden_note,
        "",
        false,
        "",
        "none",
        conf,
        None,
    )
    .await
}

/// 带联动上下文的版本：单段重写时传入相邻段落当前台词，
/// 让 LLM 保持整条片叙事连贯（不重复、口吻一致）；整单生成传空即可（本来就看得到全部段）。
/// §10.4 M5-a：章节化模板传 chapter_aware=true（启用同章共用主语/章末留钩子规则，
/// segments_json 每项带 chapter/chapter_end/order 字段）+ narration_flow（整片叙述要求）；
/// 旧模板传 chapter_aware=false、narration_flow=""，行为与之前完全一致
pub async fn generate_ad_copies_with_context(
    provider: &str,
    facts_json: &str,
    segments_json: &str,
    forbidden_note: &str,
    context_note: &str,
    chapter_aware: bool,
    narration_flow: &str,
    experience_policy: &str,
    conf: &AppConfig,
    system_prompt_template: Option<&str>,
) -> Result<String, SomaError> {
    let endpoint = resolve_text_model(Some(provider), conf);
    let model_name = endpoint.model.clone();
    let llm = create_llm_endpoint(&endpoint);

    // §10.4 章节规则：仅章节化模板启用，追加在承接规则（规则 4）之后
    let chapter_rules = if chapter_aware {
        "；分段信息中 chapter 为该句所属章节（章节是叙事单位），同一章节内的句子可共用主语，\
         不要每句重复店名或主语；标注 chapter_end=true 的分段是本章收尾句，\
         句尾要为下一章留话头（如「环境和用品都看了，接下来把价格说清楚」式过渡），让下一章能自然接上"
    } else {
        ""
    };
    let experience_note = soma_core::workorder::experience_policy_note(experience_policy);
    let sys_msg = match system_prompt_template {
        Some(tpl) if !tpl.trim().is_empty() => tpl
            .replace("{chapter_rules}", chapter_rules)
            .replace("{experience_note}", experience_note)
            .replace("{forbidden_note}", forbidden_note),
        _ => format!(
        // 2026-12-31 拼接感整改第一步：任务定义从「每段一句独立卖点」改为「连贯叙述按段切分」，
        // 新增规则 4（承接前一段话头）；规则 5-7 原样顺延（原 4-6），合规约束一字未动。
        // 2026-12-31 M5-a §10.4：规则 4 追加章节规则（chapter_aware 时），narration_flow 进 user_msg
        "你是短视频广告口播文案撰稿人。根据给定的事实字段，先撰写一条连贯的完整口播叙述（像真人从头讲到尾的一段分享），再按给定分段切分输出。\n\n\
         硬性要求：\n\
         1. 只输出一个 JSON 对象，格式：{{\"segments\":[{{\"key\":\"分段key\",\"copy\":\"文案\"}}]}}，不要代码围栏、不要任何解释\n\
         2. 每段 copy 的字数（含标点）不得超过该段给出的 char_budget，宁可短不可超\n\
         3. 口语化、有钩子，符合分段 label 的定位，像真人主播说的话\n\
         4. 整条文案必须连成一段完整叙述：后一段开头要自然承接前一段的话头\
            （用动作结果、视线引导、空间推进或话题递进衔接），全部段落连起来读是一段完整的真人分享，\
            严禁每段各自成篇、互不相干；承接方式要多样化，不得每段都用同一个连接词{}\n\
         5. 只能使用给定事实字段中的信息，严禁编造价格、功效、医疗断言、资质、销量；\
            不得把产品或项目与外貌/状态改善写成因果或功效承诺（禁用「全靠它才…」「多亏…才…」「保证」「绝对」「治好」「祛」「变白」「变年轻」等），\
            改用体验式表达（「最近在用…」「感觉…」），只描述使用体验与真实感受\n\
         6. 若分段给出 perspective（叙事视角），必须严格遵守该视角的说话人与口吻，不得串视角；\
            给出 role（说话人角色）时，文案要符合该角色的身份；\
            对话段相邻两句必须构成完整问答：后一句必须直接承接前一句的话头（回答问题/接住吐槽），\
            严禁答非所问、严禁两句方向矛盾、严禁各自成段；\
            规则优先级：视角（本条）＞ 承接（规则 4）＞ 字数（规则 2）——\
            承接必须在该段视角内完成，不得为衔接切换说话人口吻\n\
         7. 行动号召类文案使用软性合规表达（如「到店了解」「试试看」「来咨询」「私信了解」），\
            禁用「买」「下单」「抢购」「限时」「立减」等硬广词，不得承诺效果；\
            各段文案功能不得重复：号召/邀请话术只出现在 perspective 指明为号召的段落，其他段落不得出现号召话术\n\
         8. 禁止预告式元叙述：不得出现「后面说」「接下来讲」「等下告诉你」「最后再说」这类            对本段之外内容的预告；段落之间靠自然承接词衔接，不靠「预告下一段」来连接。            每段只讲 label 指定的一件事，不得提前替下一段把它的内容说完            （分段若给出 next_function，本段严禁涉及该功能的内容）；不得替其他段提问、做价值判断或制造悬念（如在非价格段提前问「划不划算/值不值/多少钱/贵不贵/合不合理」），价格/优惠/CTA 只属于对应功能段
         9. 体验声明约束（全局策略，优先级高于承接与字数）{}\n\
         10. 全部使用中文{}",
        chapter_rules,
        experience_note,
        forbidden_note
    )};
    let user_msg = format!(
        "事实字段：{}{}\n分段与字数预算：{}{}",
        facts_json,
        if narration_flow.trim().is_empty() {
            String::new()
        } else {
            format!("\n整片叙述要求：{}", narration_flow.trim())
        },
        segments_json,
        if context_note.trim().is_empty() {
            String::new()
        } else {
            format!(
                "\n\n参考段落当前台词（保持叙事连贯，不要与它们重复）：\n{}",
                context_note
            )
        }
    );

    let body = serde_json::json!({
        "model": model_name,
        "messages": [
            {"role": "system", "content": sys_msg},
            {"role": "user", "content": user_msg}
        ],
        "temperature": 0.7,
        "max_tokens": 2048,
    });

    let body_value = serde_json_to_tube_value(&body);
    let result = llm
        .chat(&body_value)
        .await
        .map_err(|e| SomaError::Llm(format!("LLM ad copy failed: {:?}", e)))?;

    let content = extract_content_from_response(&result)?;
    Ok(clean_llm_output(&content))
}

/// 需求理解：将用户简短描述提炼为结构化的视频创作参数
///
/// 对应设计文档①需求理解。LLM 解析用户意图，提取结构化创作参数。
/// 如果用户输入已经很详细（含多行或超过50字），直接构建简单结构返回。
/// 输出格式遵循文档中的 JSON 结构：theme, style, duration, aspect_ratio, audience, mood, language, platform。
pub async fn generate_intent(
    provider: &str,
    subject: &str,
    language: &str,
    aspect_ratio: &str,
    conf: &AppConfig,
) -> Result<serde_json::Value, SomaError> {
    if subject.lines().count() > 2 || subject.chars().count() > 50 {
        return Ok(serde_json::json!({
            "theme": subject,
            "style": "",
            "duration": "",
            "aspect_ratio": aspect_ratio,
            "audience": "",
            "mood": "",
            "language": if language.is_empty() { "中文" } else { language },
            "platform": ""
        }));
    }

    let endpoint = resolve_text_model(Some(provider), conf);
    let model_name = endpoint.model.clone();
    let llm = create_llm_endpoint(&endpoint);

    let sys_msg = "你是一个短视频创意策划专家。请根据用户的简短描述，提炼出结构化的视频创作参数。\
                   以JSON格式输出，包含以下字段：\n\
                   - theme: 视频主题（精炼关键词）\n\
                   - style: 视觉风格（如：唯美治愈、科技感、纪实、幽默等）\n\
                   - duration: 建议时长（如 30s、60s）\n\
                   - aspect_ratio: 画幅比例（9:16竖屏 或 16:9横屏）\n\
                   - audience: 目标受众\n\
                   - mood: 情感基调（如：温暖、希望、紧张、欢乐等）\n\
                   - language: 语言\n\
                   - platform: 目标平台（抖音、视频号、YouTube等）\n\
                   只输出JSON，不要代码围栏或解释。";

    let user_msg = format!(
        "请提炼以下视频创意：{}\n参考画幅：{}\n参考语言：{}",
        subject,
        aspect_ratio,
        if language.is_empty() {
            "中文"
        } else {
            language
        }
    );

    let body = serde_json::json!({
        "model": model_name,
        "messages": [
            {"role": "system", "content": sys_msg},
            {"role": "user", "content": user_msg}
        ],
        "temperature": 0.5,
        "max_tokens": 512,
    });

    let body_value = serde_json_to_tube_value(&body);
    let result = llm
        .chat(&body_value)
        .await
        .map_err(|e| SomaError::Llm(format!("LLM intent failed: {:?}", e)))?;

    let content = extract_content_from_response(&result)?;
    let content = clean_llm_output(&content);
    parse_intent_output(&content, subject, language, aspect_ratio)
}

/// 分镜脚本 + 提示词生成：将脚本文案拆分为分镜场景列表
///
/// 对应设计文档③分镜脚本 + ④提示词生成（合并为一次LLM调用）。
/// 将文案拆解为场景镜头，每个镜头包含完整制作指令。
/// 视觉提示词遵循公式：主体描述 + 环境/场景 + 光线/色彩 + 风格/质量 + 镜头参数。
/// LLM 以 JSON 数组格式输出 StoryboardScene 列表。
/// JSON 解析失败时回退到简单的等分拆分逻辑。
pub async fn generate_storyboard(
    provider: &str,
    subject: &str,
    script: &str,
    clip_duration: u32,
    intent: &serde_json::Value,
    conf: &AppConfig,
) -> Result<Vec<StoryboardScene>, SomaError> {
    let endpoint = resolve_text_model(Some(provider), conf);
    let model_name = endpoint.model.clone();
    let llm = create_llm_endpoint(&endpoint);

    let style = intent.get("style").and_then(|v| v.as_str()).unwrap_or("");
    let mood = intent.get("mood").and_then(|v| v.as_str()).unwrap_or("");
    let user_keywords = intent
        .get("user_visual_keywords")
        .and_then(|v| v.as_array())
        .map(|arr| {
            arr.iter()
                .filter_map(|v| v.as_str())
                .collect::<Vec<&str>>()
                .join(", ")
        })
        .unwrap_or_default();

    let keyword_instruction = if user_keywords.is_empty() {
        String::new()
    } else {
        format!(
            "\n5. 用户已指定以下视觉关键词，请在生成 visual_prompt 时优先参考并融入这些关键词：{}\n\
             请确保每个场景的 visual_prompt 都能体现对应关键词的视觉元素。", user_keywords
        )
    };

    let sys_msg = format!(
        "你是一个专业的视频分镜导演。请根据给定的视频脚本文案，将其拆分为多个分镜场景，并为每个场景生成完整的制作指令和视觉提示词。\n\n\
         输入信息：\n\
         - 主题：{}\n\
         - 视觉风格：{}\n\
         - 情感基调：{}\n\n\
         每个场景包含以下字段：\n\
         - scene_id: 场景编号（从1开始）\n\
         - duration: 该镜头时长（秒），每个场景约{}秒\n\
         - narration: 该场景旁白文本，所有场景narration按顺序合并应还原原始脚本\n\
         - visual_desc: 画面中文描述（如：近景：樱花树上花瓣随风飘落，阳光透过枝头）\n\
         - visual_prompt: 画面英文提示词，遵循公式：主体描述 + 环境/场景 + 光线/色彩 + 风格/质量 + 镜头参数\n\
           示例：cherry blossom petals gently falling from branches, soft golden morning light filtering through, \
           cinematic warm pastel tones 8K, shallow depth of field bokeh\n\
         - search_keyword: 素材搜索英文关键词（1-3个单词，简短精准，适合Pexels/Pixabay搜索）\n\
           示例：cherry blossom、ocean waves、city lights、coffee pouring、golden sunset\n\
           要求：必须是简短词组，不能是长句描述；要能搜到高质量有视觉冲击力的素材\n\
         - camera_movement: 镜头运动，从以下选择：push_in(缓慢推进), pull_out(拉远), pan_left(左摇), pan_right(右摇), \
           tilt_up(上仰), tilt_down(下俯), static(固定), zoom(变焦), tracking(跟随), aerial(航拍), close_up(特写)\n\
         - transition: 转场方式：cut(硬切-节奏感强), fade(淡入淡出-柔和抒情), dissolve(叠化-时间流逝), slide(滑动-空间转换), zoom(缩放-突出重点)\n\
         - text_overlay: 字幕叠加文本（装饰性文字，如\"春 · 起始\"，若与旁白相同则留空）\n\
         - mood: 情绪基调（如：温暖宁静、紧张悬疑、欢乐活泼等）\n\n\
         关键要求：\n\
         1. 场景数量根据脚本长度合理划分，每个场景应是一个完整的视觉画面\n\
         2. visual_prompt 必须是英文，具体、有画面感，适合AI视频生成\n\
         3. search_keyword 必须是简短英文词组（1-3个单词），精准可搜索\n\
         4. camera_movement 要与画面内容和情绪匹配\n\
         5. transition 优先使用 fade 和 dissolve（更柔和专业），避免过多 cut 导致画面跳跃\n\
         6. 镜头运动参考：固定→展示静态场景、推进→增强沉浸感、航拍→宏大场景、跟随→增强代入感、特写→强调细节{}\
         \n\n\
         以JSON数组输出：\n\
         [\n  {{\n    \"scene_id\": 1,\n    \"duration\": {},\n    \"narration\": \"场景旁白\",\n    \"visual_desc\": \"近景：樱花飘落...\",\n    \
         \"visual_prompt\": \"cherry blossom petals falling, soft golden light, cinematic, 8K\",\n    \
         \"search_keyword\": \"cherry blossom\",\n    \
         \"camera_movement\": \"push_in\",\n    \"transition\": \"fade\",\n    \"text_overlay\": \"春 · 起始\",\n    \
         \"mood\": \"温暖宁静\"\n  }}\n]\n\n\
         只输出JSON数组，不要代码围栏或解释。", subject, style, mood, clip_duration, keyword_instruction, clip_duration);

    let user_msg = format!("视频脚本：\n{}", script);

    let body = serde_json::json!({
        "model": model_name,
        "messages": [
            {"role": "system", "content": sys_msg},
            {"role": "user", "content": user_msg}
        ],
        "temperature": 0.4,
        "max_tokens": 4096,
    });

    let body_value = serde_json_to_tube_value(&body);
    let result = llm
        .chat(&body_value)
        .await
        .map_err(|e| SomaError::Llm(format!("LLM storyboard failed: {:?}", e)))?;

    let content = extract_content_from_response(&result)?;
    let content = clean_llm_output(&content);
    parse_storyboard_output(&content, script, clip_duration)
}

/// 解析分镜脚本 LLM 输出，支持多种格式和容错回退
fn parse_storyboard_output(
    content: &str,
    original_script: &str,
    clip_duration: u32,
) -> Result<Vec<StoryboardScene>, SomaError> {
    let stripped = strip_code_fence(content);

    if let Ok(scenes) = serde_json::from_str::<Vec<StoryboardScene>>(&stripped) {
        if !scenes.is_empty() {
            return Ok(scenes);
        }
    }

    if let Ok(re) = regex::Regex::new(r"(?s)\[.*\]") {
        if let Some(caps) = re.find(&stripped) {
            if let Ok(scenes) = serde_json::from_str::<Vec<StoryboardScene>>(caps.as_str()) {
                if !scenes.is_empty() {
                    return Ok(scenes);
                }
            }
        }
    }

    log!("分镜脚本JSON解析失败，回退到简单等分拆分");
    Ok(fallback_storyboard(original_script, clip_duration))
}

/// 简单等分拆分回退：按标点将脚本拆分为若干场景
fn fallback_storyboard(script: &str, clip_duration: u32) -> Vec<StoryboardScene> {
    use soma_core::models::PUNCTUATIONS;

    let sentences: Vec<&str> = script
        .split(|c: char| PUNCTUATIONS.contains(&c.to_string().as_str()))
        .filter(|s| !s.trim().is_empty())
        .collect();

    if sentences.is_empty() {
        return vec![StoryboardScene {
            scene_id: 1,
            duration: Some(clip_duration),
            narration: script.to_string(),
            visual_desc: Some(script.to_string()),
            visual_prompt: script.to_string(),
            search_keyword: None,
            camera_movement: Some("static".to_string()),
            transition: Some("cut".to_string()),
            text_overlay: None,
            mood: None,
        }];
    }

    sentences
        .iter()
        .enumerate()
        .map(|(i, s)| StoryboardScene {
            scene_id: (i + 1) as u32,
            duration: Some(clip_duration),
            narration: s.trim().to_string(),
            visual_desc: Some(s.trim().to_string()),
            visual_prompt: s.trim().to_string(),
            search_keyword: None,
            camera_movement: Some("static".to_string()),
            transition: if i + 1 < sentences.len() {
                Some("cut".to_string())
            } else {
                None
            },
            text_overlay: None,
            mood: None,
        })
        .collect()
}

/// 解析需求理解 LLM 输出，容错回退
fn parse_intent_output(
    content: &str,
    subject: &str,
    language: &str,
    aspect_ratio: &str,
) -> Result<serde_json::Value, SomaError> {
    let stripped = strip_code_fence(content);

    if let Ok(v) = serde_json::from_str::<serde_json::Value>(&stripped) {
        if v.is_object() {
            return Ok(v);
        }
    }

    if let Ok(re) = regex::Regex::new(r"(?s)\{.*\}") {
        if let Some(caps) = re.find(&stripped) {
            if let Ok(v) = serde_json::from_str::<serde_json::Value>(caps.as_str()) {
                if v.is_object() {
                    return Ok(v);
                }
            }
        }
    }

    log!("需求理解JSON解析失败，使用默认值");
    Ok(serde_json::json!({
        "theme": subject,
        "style": "",
        "duration": "",
        "aspect_ratio": aspect_ratio,
        "audience": "",
        "mood": "",
        "language": if language.is_empty() { "中文" } else { language },
        "platform": ""
    }))
}

/// 生成社交媒体发布元数据
///
/// 根据视频主题和脚本，生成适合指定社交媒体平台发布的标题、描述和标签。
/// LLM 以 JSON 格式输出，若解析失败则降级为简单结构。
///
/// 参数：
/// - `provider`: LLM 提供商名称
/// - `subject`: 视频主题
/// - `script`: 视频脚本内容
/// - `platform`: 目标社交平台（如 "tiktok"、"youtube" 等）
/// - `conf`: 全局配置引用
///
/// 返回：包含 title、description、tags 的 JSON Value，或 LLM 调用错误
pub async fn generate_social_metadata(
    provider: &str,
    subject: &str,
    script: &str,
    platform: &str,
    conf: &AppConfig,
) -> Result<serde_json::Value, SomaError> {
    let endpoint = resolve_text_model(Some(provider), conf);
    let model_name = endpoint.model.clone();
    let llm = create_llm_endpoint(&endpoint);

    let spec = get_social_platform_spec(platform);
    let label = get_social_platform_label(platform);

    let sys_msg = format!(
        "你是一个社交媒体内容优化专家。请根据给定的视频主题和脚本，\
         生成适合发布到{}的标题、描述和标签。以JSON格式输出。\
         \n约束：\n\
         1. title 最多{}字符\n\
         2. description 最多{}字符，末尾加行动号召\n\
         3. tags 为{}个以#开头的标签，无空格\n\
         4. 只输出JSON，不要代码围栏或注释",
        label, spec.title_max, spec.caption_max, spec.hashtag_count,
    );

    let user_msg = format!(
        "视频主题：{}\n视频脚本：\n{}\n目标平台：{}\n\n请输出JSON：{{\"title\":\"标题\",\"description\":\"描述\",\"tags\":[\"#标签1\"]}}",
        subject, script, label
    );

    let body = serde_json::json!({
        "model": model_name,
        "messages": [
            {"role": "system", "content": sys_msg},
            {"role": "user", "content": user_msg}
        ],
        "temperature": 0.5,
        "max_tokens": 512,
    });

    let body_value = serde_json_to_tube_value(&body);
    let result = llm
        .chat(&body_value)
        .await
        .map_err(|e| SomaError::Llm(format!("LLM social metadata failed: {:?}", e)))?;

    let content = extract_content_from_response(&result)?;
    let content = clean_llm_output(&content);

    let json_str = strip_code_fence(&content);

    // 尝试 JSON 解析，正则兜底
    let parsed = if let Ok(v) = serde_json::from_str::<serde_json::Value>(&json_str) {
        Some(v)
    } else {
        // 正则提取 {...} 块
        if let Ok(re) = regex::Regex::new(r"\{.*\}") {
            if let Some(caps) = re.find(&json_str) {
                serde_json::from_str::<serde_json::Value>(caps.as_str()).ok()
            } else {
                None
            }
        } else {
            None
        }
    };

    Ok(parsed.unwrap_or_else(|| fallback_social_metadata(subject, script, &spec)))
}

/// 社交平台规格
struct SocialPlatformSpec {
    title_max: usize,
    caption_max: usize,
    hashtag_count: usize,
}

fn get_social_platform_spec(platform: &str) -> SocialPlatformSpec {
    match platform {
        "tiktok" => SocialPlatformSpec {
            title_max: 100,
            caption_max: 2200,
            hashtag_count: 5,
        },
        "youtube_shorts" | "youtube" => SocialPlatformSpec {
            title_max: 100,
            caption_max: 5000,
            hashtag_count: 3,
        },
        "instagram_reels" | "instagram" => SocialPlatformSpec {
            title_max: 125,
            caption_max: 2200,
            hashtag_count: 8,
        },
        "facebook_reels" | "facebook" => SocialPlatformSpec {
            title_max: 125,
            caption_max: 2200,
            hashtag_count: 5,
        },
        "x" | "twitter" => SocialPlatformSpec {
            title_max: 70,
            caption_max: 280,
            hashtag_count: 3,
        },
        _ => SocialPlatformSpec {
            title_max: 100,
            caption_max: 2200,
            hashtag_count: 5,
        },
    }
}

fn get_social_platform_label(platform: &str) -> &str {
    match platform {
        "tiktok" => "TikTok",
        "youtube_shorts" | "youtube" => "YouTube Shorts",
        "instagram_reels" | "instagram" => "Instagram Reels",
        "facebook_reels" | "facebook" => "Facebook Reels",
        "x" | "twitter" => "X (Twitter)",
        "小红书" | "xiaohongshu" => "小红书",
        _ => platform,
    }
}

/// LLM 失败时的社交元数据兜底生成
fn fallback_social_metadata(
    subject: &str,
    script: &str,
    spec: &SocialPlatformSpec,
) -> serde_json::Value {
    let default_tags = [
        "#shorts",
        "#viral",
        "#trending",
        "#fyp",
        "#video",
        "#reels",
        "#creator",
        "#content",
    ];
    let tags: Vec<String> = default_tags
        .iter()
        .take(spec.hashtag_count)
        .map(|t| t.to_string())
        .collect();
    serde_json::json!({
        "title": subject.chars().take(spec.title_max).collect::<String>(),
        "description": script.chars().take(spec.caption_max).collect::<String>(),
        "tags": tags,
    })
}

/// 清理 LLM 输出中的思维块和格式标记
///
/// 推理模型（如 DeepSeek-R1、QwQ 等）会在输出中包含思维过程：
/// - `<think>...</think>` 标签
/// - 行首 `思考过程:` / `思维过程:` 等标记
///
/// 同时清除 Markdown 格式标记（# 标题、** 粗体、* 斜体等），
/// 因为视频脚本不应包含这些格式符号。
fn clean_llm_output(text: &str) -> String {
    let mut result = text.to_string();
    result = RE_THINK.replace_all(&result, "").to_string();
    result = RE_THINKING.replace_all(&result, "").to_string();
    result = RE_HEADING.replace_all(&result, "").to_string();
    result = RE_BOLD.replace_all(&result, "$1").to_string();
    result = RE_ITALIC.replace_all(&result, "$1").to_string();
    result = RE_BLANK.replace_all(&result, "\n\n").to_string();
    result.trim().to_string()
}

/// 获取 LLM 提供商配置
///
/// 根据提供商名称，从全局配置中读取对应的 API Key 和模型名称，
/// 返回 LlmProvider 枚举、API Key 和模型名称三元组。
/// 不识别的提供商名称默认使用 OpenAI 配置。
///
/// 参数：
/// - `provider`: 提供商名称字符串
/// - `conf`: 全局配置引用
///
/// 返回：(LlmProvider, api_key, model_name) 三元组，或配置错误
/// 创建 LLM 客户端：openai 提供商支持 `openai_base_url` 自定义端点
/// （本地网关 / 自建 OpenAI 兼容服务），其余走 kit 工厂固定映射
/// 解析后的模型端点：provider/凭据/端点/模型的一次性聚合
///
/// 由 [`resolve_text_model`] / [`resolve_vision_model`] 生成，
/// 交 [`create_llm_endpoint`] 构造 LLM 服务实例。
pub struct ModelEndpoint {
    /// 提供商名称（与 [app].llm_provider 同一取值体系）
    pub provider: String,
    /// kit 提供商枚举（无自定义 base_url 时走 LlmFactory 内置端点）
    pub llm_provider: LlmProvider,
    /// API Key
    pub api_key: String,
    /// OpenAI 兼容 base_url（Some 时优先于内置端点）
    pub base_url: Option<String>,
    /// 模型名称
    pub model: String,
}

/// 按提供商名构造基线端点（key/model 来自该 provider 的既有 *_api_key/*_model_name 字段）
fn endpoint_from_provider(provider: &str, conf: &AppConfig) -> ModelEndpoint {
    let (llm_provider, api_key, model) = get_provider_config(provider, conf).unwrap_or((
        LlmProvider::ChatGPT,
        String::new(),
        String::new(),
    ));
    let base_url = if provider == "openai" {
        conf.app
            .openai_base_url
            .clone()
            .filter(|s| !s.trim().is_empty())
    } else {
        None
    };
    ModelEndpoint {
        provider: provider.to_string(),
        llm_provider,
        api_key,
        base_url,
        model,
    }
}

/// 解析文本类模型端点（意图/脚本/旁白/文章/分段/字幕翻译）
///
/// - `provider_hint` 为 `Some(非空)`（工具箱按 provider 裸调用）时：直接使用该 provider
///   的标准配置，`[models.text]` 不参与（保留既有显式覆盖语义）
/// - 为 `None`/空时：`[models.text]` 逐字段覆盖 → `[app]` 全局回退
pub fn resolve_text_model(provider_hint: Option<&str>, conf: &AppConfig) -> ModelEndpoint {
    let hinted = provider_hint.filter(|s| !s.trim().is_empty());
    if let Some(p) = hinted {
        return endpoint_from_provider(p, conf);
    }
    let role = &conf.models.text;
    let provider = soma_core::config::ModelSection::non_empty(role.provider.as_deref())
        .unwrap_or_else(|| {
            conf.app
                .llm_provider
                .as_deref()
                .unwrap_or("openai")
                .to_string()
        });
    let mut ep = endpoint_from_provider(&provider, conf);
    if let Some(k) = soma_core::config::ModelSection::non_empty(role.api_key.as_deref()) {
        ep.api_key = k;
    }
    if let Some(b) = soma_core::config::ModelSection::non_empty(role.base_url.as_deref()) {
        ep.base_url = Some(b);
    }
    if let Some(m) = soma_core::config::ModelSection::non_empty(role.model.as_deref()) {
        ep.model = m;
    }
    ep
}

/// 解析视觉类模型端点（混剪关键帧内容审查，需支持图像输入）
///
/// `[models.vision]` 覆盖 → `[app].openai_vision_model_name`（仅 openai 系）→ 文本端点继承
pub fn resolve_vision_model(conf: &AppConfig) -> ModelEndpoint {
    let mut ep = resolve_text_model(None, conf);
    let role = &conf.models.vision;

    if let Some(p) = soma_core::config::ModelSection::non_empty(role.provider.as_deref()) {
        ep.provider = p.clone();
        let base = endpoint_from_provider(&p, conf);
        ep.llm_provider = base.llm_provider;
        ep.model = base.model;
        // 切换 provider 后，凭据/端点以新 provider 的标准配置为基线：
        // 文本端点的 key/base_url 属于另一个 provider，带过去调用必然鉴权失败
        //（[models.vision].api_key/base_url 的显式覆盖在下方仍然生效）
        ep.api_key = base.api_key;
        ep.base_url = base.base_url;
    }
    if let Some(k) = soma_core::config::ModelSection::non_empty(role.api_key.as_deref()) {
        ep.api_key = k;
    }
    if let Some(b) = soma_core::config::ModelSection::non_empty(role.base_url.as_deref()) {
        ep.base_url = Some(b);
    }
    if let Some(m) = soma_core::config::ModelSection::non_empty(role.model.as_deref()) {
        ep.model = m;
    } else if ep.provider == "openai" {
        if let Some(m) =
            soma_core::config::ModelSection::non_empty(conf.app.openai_vision_model_name.as_deref())
        {
            ep.model = m;
        }
    }
    ep
}

/// 从模型端点构造 LLM 服务：有自定义 base_url 走 OpenAI 兼容协议，否则走 kit 内置端点
pub fn create_llm_endpoint(ep: &ModelEndpoint) -> Box<dyn LlmService> {
    if let Some(base) = ep
        .base_url
        .as_deref()
        .map(str::trim)
        .filter(|s| !s.is_empty())
    {
        let (host, path) = split_openai_base(base);
        return Box::new(OpenAICompatible::new(&host, &path, &ep.api_key));
    }
    LlmFactory::create(ep.llm_provider, &ep.api_key)
}

/// 拆分 OpenAI 兼容 base_url 为 (host, api 版本前缀)；
/// 无 `/v1` 时默认补 `/v1`，`/v1/xxx` 形式保留子路径
fn split_openai_base(base: &str) -> (String, String) {
    if let Some(idx) = base.find("/v1") {
        let host = base[..idx].trim_end_matches('/').to_string();
        let rest = base[idx + 3..].trim_end_matches('/').to_string();
        if rest.is_empty() {
            (host, "/v1".into())
        } else {
            (format!("{host}/v1"), format!("/{rest}"))
        }
    } else {
        (base.trim_end_matches('/').to_string(), "/v1".into())
    }
}

fn get_provider_config(
    provider: &str,
    conf: &AppConfig,
) -> Result<(LlmProvider, String, String), SomaError> {
    match provider {
        "openai" => {
            let key = conf.app.openai_api_key.as_deref().unwrap_or("");
            let model = conf
                .app
                .openai_model_name
                .as_deref()
                .unwrap_or("gpt-4o-mini");
            Ok((LlmProvider::ChatGPT, key.to_string(), model.to_string()))
        }
        "deepseek" => {
            let key = conf.app.deepseek_api_key.as_deref().unwrap_or("");
            let model = conf
                .app
                .deepseek_model_name
                .as_deref()
                .unwrap_or("deepseek-chat");
            Ok((LlmProvider::DeepSeek, key.to_string(), model.to_string()))
        }
        "qwen" => {
            let key = conf.app.qwen_api_key.as_deref().unwrap_or("");
            let model = conf.app.qwen_model_name.as_deref().unwrap_or("qwen-plus");
            Ok((LlmProvider::QWen, key.to_string(), model.to_string()))
        }
        "moonshot" | "kimi" => {
            let key = conf.app.moonshot_api_key.as_deref().unwrap_or("");
            let model = conf
                .app
                .moonshot_model_name
                .as_deref()
                .unwrap_or("moonshot-v1-8k");
            Ok((LlmProvider::Kimi, key.to_string(), model.to_string()))
        }
        "ollama" => {
            let key = "";
            let model = conf.app.ollama_model_name.as_deref().unwrap_or("llama3");
            Ok((LlmProvider::Ollama, key.to_string(), model.to_string()))
        }
        "minimax" => {
            let key = conf.app.minimax_api_key.as_deref().unwrap_or("");
            let model = conf
                .app
                .minimax_model_name
                .as_deref()
                .unwrap_or("abab6.5s-chat");
            Ok((LlmProvider::ChatGPT, key.to_string(), model.to_string()))
        }
        "mimo" => {
            let key = conf.app.mimo_api_key.as_deref().unwrap_or("");
            let model = conf.app.mimo_model_name.as_deref().unwrap_or("mimo");
            Ok((LlmProvider::MiMo, key.to_string(), model.to_string()))
        }
        "gemini" => {
            // Gemini 通过 OpenAI 兼容接口调用
            let key = conf.app.gemini_api_key.as_deref().unwrap_or("");
            let model = conf
                .app
                .gemini_model_name
                .as_deref()
                .unwrap_or("gemini-2.0-flash");
            Ok((LlmProvider::ChatGPT, key.to_string(), model.to_string()))
        }
        "azure" => {
            let key = conf.app.azure_api_key.as_deref().unwrap_or("");
            let model = conf.app.azure_model_name.as_deref().unwrap_or("gpt-4o");
            Ok((LlmProvider::ChatGPT, key.to_string(), model.to_string()))
        }
        "groq" => {
            let key = conf.app.groq_api_key.as_deref().unwrap_or("");
            let model = conf
                .app
                .groq_model_name
                .as_deref()
                .unwrap_or("llama-3.1-8b-instant");
            Ok((LlmProvider::ChatGPT, key.to_string(), model.to_string()))
        }
        "grok" => {
            let key = conf.app.grok_api_key.as_deref().unwrap_or("");
            let model = conf.app.grok_model_name.as_deref().unwrap_or("grok-3");
            Ok((LlmProvider::ChatGPT, key.to_string(), model.to_string()))
        }
        "doubao" => {
            let key = conf.app.doubao_api_key.as_deref().unwrap_or("");
            let model = conf
                .app
                .doubao_model_name
                .as_deref()
                .unwrap_or("doubao-pro-32k");
            Ok((LlmProvider::Doubao, key.to_string(), model.to_string()))
        }
        "hunyuan" => {
            let key = conf.app.hunyuan_api_key.as_deref().unwrap_or("");
            let model = conf
                .app
                .hunyuan_model_name
                .as_deref()
                .unwrap_or("hunyuan-turbo");
            Ok((LlmProvider::Hunyuan, key.to_string(), model.to_string()))
        }
        "zhipu" => {
            let key = conf.app.zhipu_api_key.as_deref().unwrap_or("");
            let model = conf
                .app
                .zhipu_model_name
                .as_deref()
                .unwrap_or("glm-4-flash");
            Ok((LlmProvider::Zhipu, key.to_string(), model.to_string()))
        }
        "wenxin" => {
            let key = conf.app.wenxin_api_key.as_deref().unwrap_or("");
            let model = conf
                .app
                .wenxin_model_name
                .as_deref()
                .unwrap_or("ernie-4.0-8k");
            Ok((LlmProvider::Wenxin, key.to_string(), model.to_string()))
        }
        "xunfei" => {
            let key = conf.app.xunfei_api_key.as_deref().unwrap_or("");
            let model = conf
                .app
                .xunfei_model_name
                .as_deref()
                .unwrap_or("generalv3.5");
            Ok((LlmProvider::Xunfei, key.to_string(), model.to_string()))
        }
        "oneapi" => {
            let key = conf.app.oneapi_api_key.as_deref().unwrap_or("");
            let model = conf
                .app
                .oneapi_model_name
                .as_deref()
                .unwrap_or("gpt-4o-mini");
            Ok((LlmProvider::ChatGPT, key.to_string(), model.to_string()))
        }
        "aihubmix" => {
            let key = conf.app.aihubmix_api_key.as_deref().unwrap_or("");
            let model = conf
                .app
                .aihubmix_model_name
                .as_deref()
                .unwrap_or("gpt-4o-mini");
            Ok((LlmProvider::ChatGPT, key.to_string(), model.to_string()))
        }
        "evolink" => {
            let key = conf.app.evolink_api_key.as_deref().unwrap_or("");
            let model = conf
                .app
                .evolink_model_name
                .as_deref()
                .unwrap_or("gpt-4o-mini");
            Ok((LlmProvider::ChatGPT, key.to_string(), model.to_string()))
        }
        "aiml" | "aimlapi" => {
            let key = conf.app.aimlapi_api_key.as_deref().unwrap_or("");
            let model = conf
                .app
                .aimlapi_model_name
                .as_deref()
                .unwrap_or("gpt-4o-mini");
            Ok((LlmProvider::ChatGPT, key.to_string(), model.to_string()))
        }
        "modelscope" => {
            let key = conf.app.modelscope_api_key.as_deref().unwrap_or("");
            let model = conf
                .app
                .modelscope_model_name
                .as_deref()
                .unwrap_or("qwen-turbo");
            Ok((LlmProvider::ChatGPT, key.to_string(), model.to_string()))
        }
        "pollinations" => {
            let key = conf.app.pollinations_api_key.as_deref().unwrap_or("");
            let model = conf
                .app
                .pollinations_model_name
                .as_deref()
                .unwrap_or("openai");
            Ok((LlmProvider::ChatGPT, key.to_string(), model.to_string()))
        }
        "g4f" => {
            let key = "";
            let model = conf.app.g4f_model_name.as_deref().unwrap_or("gpt-4o-mini");
            Ok((LlmProvider::ChatGPT, key.to_string(), model.to_string()))
        }
        "cloudflare" => {
            let key = conf.app.openai_api_key.as_deref().unwrap_or("");
            let model = conf
                .app
                .openai_model_name
                .as_deref()
                .unwrap_or("@cf/meta/llama-3-8b-instruct");
            Ok((LlmProvider::ChatGPT, key.to_string(), model.to_string()))
        }
        "litellm" => {
            let key = conf.app.oneapi_api_key.as_deref().unwrap_or("");
            let model = conf
                .app
                .litellm_model_name
                .as_deref()
                .unwrap_or("gpt-4o-mini");
            Ok((LlmProvider::ChatGPT, key.to_string(), model.to_string()))
        }
        _ => {
            let key = conf.app.openai_api_key.as_deref().unwrap_or("");
            let model = conf
                .app
                .openai_model_name
                .as_deref()
                .unwrap_or("gpt-4o-mini");
            Ok((LlmProvider::ChatGPT, key.to_string(), model.to_string()))
        }
    }
}

/// 从 LLM 响应中提取文本内容
///
/// 解析标准的 OpenAI 格式响应，从 choices[0].message.content 路径提取内容。
/// 若解析失败则直接返回整个响应的字符串形式。
///
/// 参数：
/// - `result`: LLM 响应的 tube::Value
///
/// 返回：提取的文本内容
fn extract_content_from_response(result: &tube::Value) -> Result<String, SomaError> {
    if let Some(choices) = result.get("choices") {
        if let Some(arr) = choices.as_array() {
            if let Some(first) = arr.first() {
                if let Some(msg) = first.get("message") {
                    if let Some(content) = msg.get("content") {
                        return Ok(content.to_string());
                    }
                }
            }
        }
    }
    // 服务商错误负载（无 choices，形如 {"code": 4xxxx, "msg": ...}）：
    // 此前会被原样当作内容返回，造成"功能成功但产物是错误 JSON"的假阳性
    if let Some(code) = result.get("code").and_then(|v| v.as_i64()) {
        if code != 0 && code != 200 {
            let msg = result
                .get("msg")
                .or_else(|| result.get("message"))
                .and_then(|v| v.as_str())
                .unwrap_or_else(|| "未知错误".to_string());
            return Err(SomaError::Llm(format!(
                "LLM 服务商返回错误（code {code}）: {msg}"
            )));
        }
    }
    let text = result.to_string();
    if text.trim().is_empty() || text == "null" {
        return Err(SomaError::Llm("LLM 响应为空".into()));
    }
    Ok(text)
}

/// 将 serde_json::Value 转换为 tube::Value
///
/// 利用 tube::Value 的 from_serialize 方法进行序列化转换，
/// 转换失败时返回 Null 值
fn serde_json_to_tube_value(json: &serde_json::Value) -> tube::Value {
    tube::Value::from_serialize(json).unwrap_or(tube::Value::Null)
}

/// 解析 LLM 关键词提取输出，支持多种格式
///
/// 三阶段解析策略：
/// 1. 尝试 JSON 数组解析（去除代码围栏后）
/// 2. 正则提取 [...] 块后 JSON 解析
/// 3. 逗号/换行分隔字符串解析（兜底）
fn parse_terms_output(content: &str, amount: usize) -> Vec<String> {
    let stripped = strip_code_fence(content);

    // 阶段1：直接 JSON 解析
    if let Ok(arr) = serde_json::from_str::<Vec<serde_json::Value>>(&stripped) {
        let terms: Vec<String> = arr
            .iter()
            .filter_map(|v| v.as_str().map(String::from))
            .filter(|t| !t.is_empty())
            .take(amount)
            .collect();
        if !terms.is_empty() {
            return terms;
        }
    }

    // 阶段2：正则提取 [...] 块
    if let Ok(re) = regex::Regex::new(r"\[.*\]") {
        if let Some(caps) = re.find(&stripped) {
            if let Ok(arr) = serde_json::from_str::<Vec<serde_json::Value>>(caps.as_str()) {
                let terms: Vec<String> = arr
                    .iter()
                    .filter_map(|v| v.as_str().map(String::from))
                    .filter(|t| !t.is_empty())
                    .take(amount)
                    .collect();
                if !terms.is_empty() {
                    return terms;
                }
            }
        }
    }

    // 阶段3：逗号/换行分隔字符串兜底
    content
        .split(&[',', '\u{FF0C}', '\n'][..])
        .map(|t| t.trim().to_string())
        .filter(|t| !t.is_empty())
        .take(amount)
        .collect()
}

/// 去除 LLM 输出中可能包裹的 Markdown 代码围栏
fn strip_code_fence(text: &str) -> String {
    let t = text.trim();
    if t.starts_with("```") {
        let t = RE_CODE_FENCE_OPEN.replace(t, "").to_string();
        RE_CODE_FENCE_CLOSE.replace(&t, "").trim().to_string()
    } else {
        t.to_string()
    }
}

// ============ llm.mix_narration：混剪片段旁白介绍词 ============

/// 混剪片段上下文（生成介绍词的输入）
#[derive(Debug, Clone, serde::Serialize, serde::Deserialize)]
pub struct MixClipContext {
    /// 片段编号（从 1 开始）
    pub clip_id: u32,
    /// 源视频显示名
    pub source_name: String,
    /// 片段时长（秒）
    pub duration: f64,
    /// 用户对该片段的可选描述
    #[serde(default)]
    pub description: Option<String>,
}

/// 混剪旁白：为每个片段生成一句口语化介绍词
///
/// 输入片段清单（编号/源名/时长/可选用户描述），输出逐片段旁白。
/// 注意：系统无法读取视频画面内容，介绍词依据主题、源文件名与用户描述撰写。
/// JSON 解析失败或条目缺失时返回 Err，由调用方决定降级策略。
pub async fn generate_mix_narration(
    provider: &str,
    subject: &str,
    language: &str,
    clips: &[MixClipContext],
    conf: &AppConfig,
) -> Result<Vec<(u32, String)>, SomaError> {
    let endpoint = resolve_text_model(Some(provider), conf);
    let model_name = endpoint.model.clone();
    let llm = create_llm_endpoint(&endpoint);

    let lang_instruction = if language.is_empty() || language == "zh-CN" {
        "中文"
    } else if language == "en-US" {
        "English"
    } else {
        language
    };

    let mut clip_lines = String::new();
    for c in clips {
        let desc = c
            .description
            .as_deref()
            .map(|d| format!("，用户描述：{}", d))
            .unwrap_or_default();
        clip_lines.push_str(&format!(
            "- clip_id={}: 源视频「{}」（片段时长 {:.1} 秒）{}\n",
            c.clip_id, c.source_name, c.duration, desc
        ));
    }

    let sys_msg = format!(
        "你是一个专业的短视频旁白撰稿人。用户正在把多个视频片段混剪成一条成片，\
         需要为每个片段写一句衔接自然的口语化介绍词。\n\
         要求：\n\
         1. 每个片段一句介绍词，围绕统一主题「{subject}」展开，相邻片段用承接词衔接（如「接下来」「再来看」）\n\
         2. 介绍词适合 TTS 朗读，简短有力，每个不超过 40 字\n\
         3. 语言：{lang_instruction}\n\
         4. 只输出 JSON 数组，不要代码围栏或任何解释，格式：\n\
         [{{\"clip_id\": 1, \"narration\": \"介绍词\"}}]\n\
         clip_id 必须与输入一一对应，条目数必须等于 {}",
        clips.len()
    );

    let user_msg = format!("混剪主题：{}\n片段清单：\n{}", subject, clip_lines);

    let body = serde_json::json!({
        "model": model_name,
        "messages": [
            {"role": "system", "content": sys_msg},
            {"role": "user", "content": user_msg}
        ],
        "temperature": 0.5,
        "max_tokens": 2048,
    });

    let body_value = serde_json_to_tube_value(&body);
    let result = llm
        .chat(&body_value)
        .await
        .map_err(|e| SomaError::Llm(format!("LLM mix narration failed: {:?}", e)))?;

    let content = extract_content_from_response(&result)?;
    let content = clean_llm_output(&content);
    parse_mix_narration_output(&content, clips)
}

/// 解析混剪旁白 LLM 输出（容忍代码围栏与前后杂文）
fn parse_mix_narration_output(
    content: &str,
    clips: &[MixClipContext],
) -> Result<Vec<(u32, String)>, SomaError> {
    #[derive(serde::Deserialize)]
    struct Item {
        clip_id: u32,
        narration: String,
    }

    let stripped = strip_code_fence(content);
    let mut parsed: Option<Vec<Item>> = None;

    if let Ok(items) = serde_json::from_str::<Vec<Item>>(&stripped) {
        parsed = Some(items);
    } else if let Ok(re) = regex::Regex::new(r"(?s)\[.*\]") {
        if let Some(caps) = re.find(&stripped) {
            if let Ok(items) = serde_json::from_str::<Vec<Item>>(caps.as_str()) {
                parsed = Some(items);
            }
        }
    }

    // 防御：整体是含 items 字段的对象时取字段（E2E 实测过的 LLM 输出形态）
    if parsed.is_none() {
        if let Ok(v) = serde_json::from_str::<serde_json::Value>(&stripped) {
            if let Some(arr) = v.get("items").and_then(|x| x.as_array()) {
                parsed =
                    serde_json::from_value::<Vec<Item>>(serde_json::Value::Array(arr.clone())).ok();
            }
        }
    }

    let items = parsed.ok_or_else(|| {
        // 按字符截取：中文按字节切会落在多字节字符中间直接 panic
        SomaError::Llm(format!(
            "混剪旁白 JSON 解析失败: {}",
            content.chars().take(200).collect::<String>()
        ))
    })?;

    let mut result = Vec::new();
    for c in clips {
        match items.iter().find(|it| it.clip_id == c.clip_id) {
            Some(item) => result.push((c.clip_id, item.narration.clone())),
            None => {
                return Err(SomaError::Llm(format!(
                    "混剪旁白缺少 clip_id={} 的条目",
                    c.clip_id
                )))
            }
        }
    }
    Ok(result)
}

// ===== 混剪内容审查与文章式智能方案 =====

/// 文章片段方案：LLM 把解说文章的句子分组，并为每组分配最契合的画面
#[derive(Debug, Clone, serde::Deserialize)]
pub struct ArticleSegment {
    /// 源视频索引（从 0 开始）
    pub source_index: usize,
    /// 该片段覆盖的文章句子编号（按文章顺序）
    ///
    /// 注意：截取起点（start）不由 LLM 给出——它没有逐秒的画面依据；
    /// 由调用方按源内均匀采样确定性生成，保证画面分布可预期。
    pub sentence_ids: Vec<usize>,
}

/// 把解说文章按句读切分为句子（保留标点，丢弃空白句）
///
/// 仅按句末标点切分，换行不作为断句依据（LLM 文章的段落换行会产生超短句）。
pub fn split_article_sentences(article: &str) -> Vec<String> {
    let mut sentences: Vec<String> = Vec::new();
    let mut cur = String::new();
    for ch in article.chars() {
        cur.push(ch);
        if matches!(ch, '。' | '！' | '？' | '!' | '?' | '；' | ';') {
            let sentence = cur.trim().to_string();
            if !sentence.is_empty() {
                sentences.push(sentence);
            }
            cur.clear();
        }
    }
    let tail = cur.trim().to_string();
    if !tail.is_empty() {
        sentences.push(tail);
    }
    sentences
}

/// 自动分组：按字数把句子聚成片段（LLM 分段失败时的降级策略）
pub fn group_sentences_auto(sentences: &[String]) -> Vec<Vec<usize>> {
    const TARGET_CHARS: usize = 35;
    let mut groups: Vec<Vec<usize>> = Vec::new();
    let mut cur: Vec<usize> = Vec::new();
    let mut chars = 0usize;
    for (i, sentence) in sentences.iter().enumerate() {
        cur.push(i);
        chars += sentence.chars().count();
        if chars >= TARGET_CHARS {
            groups.push(std::mem::take(&mut cur));
            chars = 0;
        }
    }
    if !cur.is_empty() {
        groups.push(cur);
    }
    groups
}

/// 将图片文件读取并编码为 data URL
fn image_to_data_url(path: &str) -> Result<String, SomaError> {
    use base64::Engine;
    let data = std::fs::read(path).map_err(|e| SomaError::Llm(format!("读取关键帧失败: {}", e)))?;
    let b64 = base64::engine::general_purpose::STANDARD.encode(&data);
    Ok(format!("data:image/jpeg;base64,{}", b64))
}

/// 带指数退避的 LLM chat 重试封装（500ms 起步，逐次翻倍）
async fn chat_with_retry(
    llm: &dyn LlmService,
    body: &tube::Value,
    attempts: usize,
    what: &str,
) -> Result<tube::Value, SomaError> {
    let mut last_err: Option<String> = None;
    for i in 0..attempts {
        match llm.chat(body).await {
            Ok(v) => return Ok(v),
            Err(e) => {
                log::warn!("{} 第 {}/{} 次调用失败: {}", what, i + 1, attempts, e);
                last_err = Some(format!("{:?}", e));
                if i + 1 < attempts {
                    tokio::time::sleep(std::time::Duration::from_millis(
                        500u64 * 2u64.pow(i as u32),
                    ))
                    .await;
                }
            }
        }
    }
    Err(SomaError::Llm(format!(
        "{} 重试 {} 次后仍失败: {}",
        what,
        attempts,
        last_err.unwrap_or_default()
    )))
}

/// 分析单个视频内容：将关键帧（带时间标签）与原声转写发送给多模态 LLM，返回内容描述
///
/// - `provider`: LLM 提供商名称
/// - `video_name`: 视频文件名
/// - `video_description`: 用户可选填的视频简介
/// - `video_duration`: 视频总时长（秒），用于让 LLM 的"时间点"描述有依据
/// - `keyframes`: 关键帧列表（采集时刻秒, 图片路径）
/// - `transcript`: 原声转写文本（whisper 可用时有值；描述需结合人声内容）
/// - `conf`: 全局配置
pub async fn analyze_video_content(
    _provider: &str,
    video_name: &str,
    video_description: Option<&str>,
    video_duration: f64,
    keyframes: &[(f64, String)],
    transcript: Option<&str>,
    conf: &AppConfig,
) -> Result<String, SomaError> {
    let endpoint = resolve_vision_model(conf);
    let model_name = endpoint.model.clone();
    let llm = create_llm_endpoint(&endpoint);

    let transcript_block = transcript
        .map(|t| {
            format!(
                "\n\n该视频的原声转写文本（画面内容需与它相互印证）：\n{}",
                t
            )
        })
        .unwrap_or_default();

    let sys_msg = format!(
        "你是一个专业的视频内容分析师。用户会给你一组从视频中按时间均匀提取的关键帧截图，\
        并告知视频总时长与每个关键帧的采集时刻，请输出一份结构化的视频内容描述。\n\
        要求：\n\
        1. 描述视频的整体主题和风格\n\
        2. 按时间顺序列出关键画面内容，时间点必须使用给定的采集时刻（不要自己编造）\n\
        3. 标注画面中的亮点/精彩片段（如人物特写、风景全景、动作场面等）\n\
        4. 若提供了原声转写文本，请把人声里提到的内容与画面结合描述\n\
        5. 用简洁的中文输出，不超过 300 字{}",
        transcript_block
    );

    let desc_line = video_description
        .map(|d| format!("用户提供的简介：{}\n", d))
        .unwrap_or_default();

    let frame_list = keyframes
        .iter()
        .enumerate()
        .map(|(k, (t, _))| format!("第 {} 帧 = 第 {:.1} 秒画面；", k + 1, t))
        .collect::<String>();

    let user_text = format!(
        "视频文件名：{}（总时长 {:.1} 秒）\n关键帧采集时刻：{}{}请分析以下关键帧画面内容：",
        video_name, video_duration, frame_list, desc_line
    );

    let mut content_items = vec![serde_json::json!({
        "type": "text",
        "text": user_text
    })];

    for (_, kf_path) in keyframes {
        match image_to_data_url(kf_path) {
            Ok(data_url) => {
                content_items.push(serde_json::json!({
                    "type": "image_url",
                    "image_url": { "url": data_url }
                }));
            }
            Err(e) => {
                log::warn!("跳过关键帧 {}: {}", kf_path, e);
            }
        }
    }

    let body = serde_json::json!({
        "model": model_name,
        "messages": [
            {"role": "system", "content": sys_msg},
            {"role": "user", "content": content_items}
        ],
        "temperature": 0.3,
        "max_tokens": 2048,
    });

    let body_value = serde_json_to_tube_value(&body);
    let result = chat_with_retry(&*llm, &body_value, 3, "视频内容分析").await?;

    let content = extract_content_from_response(&result)?;
    Ok(clean_llm_output(&content))
}

/// 根据参考视频的内容分析 + 带时间轴原声转写，拆解出可复用剧本模板 + 台词库
///
/// 输出严格 JSON（不含代码围栏），结构对齐 ScriptTemplate + CopyPreset：
/// 模板段、素材槽位、事实字段、文案字段、提示词、章节/视觉基线、逐段台词。
pub async fn extract_ad_template_from_video(
    provider: &str,
    analysis: &str,
    transcript_timeline: Option<&str>,
    duration_secs: f64,
    industry_hint: Option<&str>,
    conf: &AppConfig,
) -> Result<String, SomaError> {
    let endpoint = resolve_text_model(Some(provider), conf);
    let model_name = endpoint.model.clone();
    let llm = create_llm_endpoint(&endpoint);

    let sys_msg = r#"你是短视频剧本结构拆解专家。根据参考视频的画面分析、原声转写和总时长，拆解出一个可被复用生产的「剧本模板」和「台词库」。

只输出一个 JSON 对象，不要代码围栏、不要解释。输出必须精简，总长度尽量控制在 1800 字以内。结构：
{
  "name": "模板名称（简短说明片型和场景）",
  "industry": "美肤/餐饮/其他",
  "narration_flow": "整片连续叙述要求（可选，<=60字）",
  "chapters": [{"key":"ch1","title":"第一章 · ...","goal":"叙事目标（<=30字）"}],
  "segments": [
    {
      "key": "segment_key",
      "title": "① 段标题",
      "seg_type": "ai_host | live | narration_over_live",
      "target_duration_secs": 4.0,
      "chapter_key": "ch1",
      "shot_no": 1,
      "material_slots": [{"code":"H1","kind":"photo | video","label":"槽位名称（简短）"}],
      "fact_fields": [{"key":"product_name","label":"展示标签","field_type":"text | choice","required":true,"options":[]}],
      "copy_fields": [{"key":"hook","label":"开场口播","char_budget":18}],
      "prompt_template": "AI 段画面提示词（<=80字，[@图1] 引用槽位，{copy_key} 引用台词）；实拍段填 null",
      "narrative_perspective": "本段叙事视角/口吻（<=40字）",
      "tts_copy_key": "旁白段引用 copy key，可 null",
      "continuity_in": "承接上一镜画面（首镜 null，<=20字）",
      "continuity_out": "本镜结束定格（<=20字）",
      "title_overlay": {"text":"花字文本","style":"title_yellow | title_sticker | price_big"}
    }
  ],
  "copy_preset": {
    "name": "原片拆解·默认",
    "evidence_policy": "none | real",
    "values": {"hook": "台词文本"}
  }
}

拆解要求（务必精简，避免长篇描述）：
1. 段划分跟随原片叙事节奏与镜头切换：时长之和接近参考视频总时长，每段 2~8 秒；转场/换场景/换动作才切镜，最多 8 段。
2. 每段至少 1 个 copy_fields（key 全模板唯一）；copy_preset.values 必须覆盖全部 copy key，台词贴近原片口播，单句不超过 char_budget。
3. material_slots 每段 1~3 个即可（人物/产品/门店/菜品/视频参考）；不要写 rules。
4. fact_fields 只声明本模板需填写的关键信息（product_name/highlight/price_info/business_name/cta_type 等），每段最多 2 个。
5. 区分 AI 段（ai_host）与实拍/旁白段（live / narration_over_live）；不要求难以拍摄的素材。
6. 合规：不编造功效/价格/资质，不用绝对化/疗效词；默认不写第一人称体验声明（evidence_policy=none），确需才标 real。
7. 不要输出 visual_style/transition_logic/shot_transition/camera_motion/narration_goal，这些由系统补默认。
8. 复用参数化（重要）：copy_preset.values 与 title_overlay.text 中凡涉及原片具体的品牌名/门店名/产品名/项目名/价格数字/行动号召，必须使用 {fact_key} 占位符（如 {business_name}/{product_name}/{price_info}/{cta_type}），并在对应段 fact_fields 声明该字段；禁止写死原片具体品牌、具体价格、具体项目名。若同一模板有多项不同价格/卖点，分别用 {price_info}/{price_info_b}/{highlight}/{highlight_b} 独立 key 并在 fact_fields 声明。
9. prompt_template 只描述画面主体、动作、光线和机位，禁止写“画面字幕/口播字幕/贴纸/花字/手机界面”等会与后期字幕冲突的内容；花字统一用 title_overlay 表达。"#;

    let industry_line = industry_hint
        .filter(|s| !s.trim().is_empty())
        .map(|s| format!("指定行业：{}\n", s.trim()))
        .unwrap_or_default();
    let transcript_block = transcript_timeline
        .filter(|s| !s.trim().is_empty())
        .map(|s| format!("\n\n带时间轴原声转写：\n{}", s))
        .unwrap_or_else(|| "\n\n未取得原声转写，请主要依据画面分析推断台词结构。".to_string());

    let user_msg = format!(
        "参考视频总时长：{:.2} 秒\n{}画面分析：\n{}{}",
        duration_secs, industry_line, analysis, transcript_block
    );

    let body = serde_json::json!({
        "model": model_name,
        "messages": [
            {"role": "system", "content": sys_msg},
            {"role": "user", "content": user_msg}
        ],
        "temperature": 0.1,
        "max_tokens": 8192,
    });

    let body_value = serde_json_to_tube_value(&body);
    let result = chat_with_retry(&*llm, &body_value, 3, "视频模板拆解").await?;
    let content = extract_content_from_response(&result)?;
    Ok(clean_llm_output(&content))
}

/// 根据画面内容审查文档生成一篇完整的解说文章
///
/// 文章是混剪成片的配音文案：基于画面实际内容成文，一气呵成，
/// 不逐个介绍视频、不提文件名；主题仅作方向参考。
///
/// - `provider`: LLM 提供商名称
/// - `subject`: 混剪主题（方向参考）
/// - `content_review`: 所有视频的内容审查文档（画面分析 + 原声转写，拼接文本）
/// - `sources`: 源视频信息列表（名称、时长、简介、原声转写摘要）
/// - `target_seconds`: 成片目标时长（秒），文章字数按它控制
/// - `conf`: 全局配置
pub async fn generate_mix_article(
    provider: &str,
    subject: &str,
    content_review: &str,
    sources: &[(String, f64, Option<String>, Option<String>)],
    target_seconds: u32,
    conf: &AppConfig,
) -> Result<String, SomaError> {
    let endpoint = resolve_text_model(Some(provider), conf);
    let model_name = endpoint.model.clone();
    let llm = create_llm_endpoint(&endpoint);

    let mut source_lines = String::new();
    for (i, (name, dur, desc, transcript)) in sources.iter().enumerate() {
        let desc_str = desc
            .as_deref()
            .map(|d| format!("，简介：{}", d))
            .unwrap_or_default();
        let ts_str = transcript
            .as_deref()
            .map(|t| format!("，原声要点：{}", t))
            .unwrap_or_default();
        source_lines.push_str(&format!(
            "- 素材{}「{}」：时长 {:.1}s{}{}\n",
            i, name, dur, desc_str, ts_str
        ));
    }

    // 中文配音约 4.2 字/秒：按目标成片时长换算文章字数区间
    let target_chars = (target_seconds as f64 * 4.2) as usize;
    let char_lo = (target_chars * 4 / 5).max(60);
    let char_hi = target_chars * 6 / 5;

    let sys_msg = format!(
        "你是一个短视频解说文案作者。用户提供了多段源视频的画面内容分析与原声转写和一个混剪主题，\
        请根据素材的实际内容写一篇完整连贯的解说文章，作为成片的配音文案。\n\
        要求：\n\
        1. 文章的核心素材必须是素材中的实际内容：人物、场景、动作、事件、原声里说到的话题\n\
        2. 主题「{}」只作为大致方向参考；若主题与素材内容关联不大，以素材内容为准\n\
        3. 这是一篇完整的文章：开头引入、中间展开、结尾收束，全文一气呵成\n\
        4. 严禁逐个介绍视频（如“这段视频里”“下一个视频”），严禁提到文件名，听众只会听到一篇流畅的文章\n\
        5. 语言口语化、有感染力，适合配音朗读\n\
        6. 全文 {}~{} 字（成片目标时长 {} 秒，字数必须严格控制，宁短勿长），直接输出正文，不要标题、不要解释",
        subject, char_lo, char_hi, target_seconds
    );

    let user_msg = format!(
        "混剪主题：{}\n\n画面素材清单：\n{}\n画面与原声分析文档：\n{}",
        subject, source_lines, content_review
    );

    let body = serde_json::json!({
        "model": model_name,
        "messages": [
            {"role": "system", "content": sys_msg},
            {"role": "user", "content": user_msg}
        ],
        "temperature": 0.7,
        "max_tokens": 4096,
    });

    let body_value = serde_json_to_tube_value(&body);
    let result = chat_with_retry(&*llm, &body_value, 3, "解说文章生成").await?;

    let content = extract_content_from_response(&result)?;
    let mut article = clean_llm_output(&content);
    if article.trim().is_empty() {
        return Err(SomaError::Llm("解说文章为空".into()));
    }

    // 长度兜底：明显低于目标区间下限时补写一次（LLM 无视字数的常见问题）
    if (article.chars().count() as f64) < char_lo as f64 * 0.8 {
        log::warn!(
            "解说文章仅 {} 字（目标 {}~{}），触发扩写补写",
            article.chars().count(),
            char_lo,
            char_hi
        );
        let retry_user = format!(
            "{}\n\n你上一次的输出只有 {} 字，低于要求的 {}~{} 字。请保留原有内容并按素材实际内容扩充到目标字数，直接输出完整正文：",
            user_msg,
            article.chars().count(),
            char_lo,
            char_hi
        );
        let body2 = serde_json::json!({
            "model": model_name,
            "messages": [
                {"role": "system", "content": sys_msg},
                {"role": "user", "content": retry_user}
            ],
            "temperature": 0.7,
            "max_tokens": 4096,
        });
        if let Ok(result2) =
            chat_with_retry(&*llm, &serde_json_to_tube_value(&body2), 2, "解说文章扩写").await
        {
            if let Ok(content2) = extract_content_from_response(&result2) {
                let article2 = clean_llm_output(&content2);
                if article2.chars().count() > article.chars().count() {
                    article = article2;
                }
            }
        }
    }
    Ok(article)
}

/// 把解说文章的句子组织成片段，并为每组分配画面内容最契合的视频区间
///
/// 输出的 [`ArticleSegment::sentence_ids`] 应不重不漏覆盖全部句子；
/// 调用方负责校验覆盖完整性，失败时降级为 [`group_sentences_auto`] 自动分组。
///
/// - `provider`: LLM 提供商名称
/// - `sentences`: 文章切句结果（带编号展示给 LLM）
/// - `content_review`: 所有视频的内容审查文档（画面分析 + 原声转写，拼接文本）
/// - `sources`: 源视频信息列表（名称、时长、简介、原声转写摘要）
/// - `target_seconds`: 成片目标时长（秒），片段数量按它控制
/// - `conf`: 全局配置
pub async fn map_article_to_clips(
    provider: &str,
    sentences: &[String],
    content_review: &str,
    sources: &[(String, f64, Option<String>, Option<String>)],
    target_seconds: u32,
    conf: &AppConfig,
) -> Result<Vec<ArticleSegment>, SomaError> {
    let endpoint = resolve_text_model(Some(provider), conf);
    let model_name = endpoint.model.clone();
    let llm = create_llm_endpoint(&endpoint);

    let mut sentence_lines = String::new();
    for (i, s) in sentences.iter().enumerate() {
        sentence_lines.push_str(&format!("[{}] {}\n", i, s));
    }
    let mut source_lines = String::new();
    for (i, (name, dur, desc, transcript)) in sources.iter().enumerate() {
        let desc_str = desc
            .as_deref()
            .map(|d| format!("，简介：{}", d))
            .unwrap_or_default();
        let ts_str = transcript
            .as_deref()
            .map(|t| format!("，原声要点：{}", t))
            .unwrap_or_default();
        source_lines.push_str(&format!(
            "- 素材{}「{}」：总时长 {:.1}s{}{}\n",
            i, name, dur, desc_str, ts_str
        ));
    }

    let suggested_segments = ((target_seconds as f64 / 8.0).ceil() as usize).clamp(3, 15);

    let sys_msg = "你是一个专业的视频混剪导演。用户提供了一篇解说文章（已按句编号）和多段源视频的画面内容分析与原声转写，\
        请把文章句子组织成若干片段，并为每个片段挑选画面与原声内容最契合的源视频。\n\
        要求：\n\
        1. sentence_ids 必须按文章顺序连续，各片段依次拼接后覆盖全文所有句子，不重不漏\n\
        2. 每个片段选择画面与原声内容和该段文字最匹配的素材（source_index）；截取起点由系统按素材内均匀采样决定，你不需要输出 start\n\
        3. 不要求每段素材都被使用，也允许同一素材多次使用，一切以内容契合度为准\n\
        4. 只输出 JSON 数组，不要代码围栏和解释，格式：\n\
        [{\"source_index\": 0, \"sentence_ids\": [0, 1]}]";

    let sys_msg = format!("{}\n片段数量控制在 {} 个左右", sys_msg, suggested_segments);

    let user_msg = format!(
        "解说文章（按句编号）：\n{}\n可用画面素材（含原声转写摘要）：\n{}\n画面与原声分析文档：\n{}",
        sentence_lines, source_lines, content_review
    );

    let body = serde_json::json!({
        "model": model_name,
        "messages": [
            {"role": "system", "content": sys_msg},
            {"role": "user", "content": user_msg}
        ],
        "temperature": 0.3,
        "max_tokens": 4096,
    });

    let body_value = serde_json_to_tube_value(&body);
    let result = chat_with_retry(&*llm, &body_value, 3, "文章分段匹配").await?;

    let content = extract_content_from_response(&result)?;
    let content = clean_llm_output(&content);
    let stripped = strip_code_fence(&content);

    let segments: Vec<ArticleSegment> =
        if let Ok(items) = serde_json::from_str::<Vec<ArticleSegment>>(&stripped) {
            items
        } else if let Ok(re) = regex::Regex::new(r"(?s)\[.*\]") {
            let re_match = re.find(&stripped).ok_or_else(|| {
                SomaError::Llm(format!(
                    "文章分段 JSON 解析失败: {}",
                    content.chars().take(200).collect::<String>()
                ))
            })?;
            serde_json::from_str::<Vec<ArticleSegment>>(re_match.as_str())
                .map_err(|e| SomaError::Llm(format!("文章分段 JSON 解析失败: {}", e)))?
        } else {
            return Err(SomaError::Llm(format!(
                "文章分段 JSON 解析失败: {}",
                content.chars().take(200).collect::<String>()
            )));
        };

    if segments.is_empty() {
        return Err(SomaError::Llm("文章分段结果为空".into()));
    }

    Ok(segments)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn split_sentences_keeps_punctuation_and_order() {
        let s = split_article_sentences("今天天气真好。我们出去玩吧！怎么样？");
        assert_eq!(s, vec!["今天天气真好。", "我们出去玩吧！", "怎么样？"]);
    }

    #[test]
    fn split_sentences_handles_tail_without_punctuation() {
        let s = split_article_sentences("第一句。还有一句没结尾");
        assert_eq!(s, vec!["第一句。", "还有一句没结尾"]);
    }

    #[test]
    fn group_sentences_auto_covers_all_indices() {
        let sentences: Vec<String> = (0..10)
            .map(|i| format!("这是第{}句话，稍微长一点。", i))
            .collect();
        let groups = group_sentences_auto(&sentences);
        let flat: Vec<usize> = groups.iter().flat_map(|g| g.iter().copied()).collect();
        assert_eq!(flat, (0..10).collect::<Vec<usize>>());
        assert!(groups.len() >= 2);
    }
}

#[cfg(test)]
mod model_role_tests {
    use super::*;
    use soma_core::config::AppConfig;

    /// 空 [models] 段：回退 [app] 全局 provider 链
    #[test]
    fn resolve_text_falls_back_to_global() {
        let mut conf = AppConfig::default();
        conf.app.llm_provider = Some("deepseek".into());
        let ep = resolve_text_model(None, &conf);
        assert_eq!(ep.provider, "deepseek");
        assert_eq!(ep.model, "deepseek-chat");
    }

    /// [models.text].provider 覆盖：切换 provider 并取其默认模型
    #[test]
    fn resolve_text_role_provider_overrides() {
        let mut conf = AppConfig::default();
        conf.models.text.provider = Some("openai".into());
        let ep = resolve_text_model(None, &conf);
        assert_eq!(ep.provider, "openai");
        assert_eq!(ep.model, "gpt-4o-mini");
    }

    /// [models.text].model 覆盖：仅换模型，provider 继承全局
    #[test]
    fn resolve_text_role_model_overrides() {
        let mut conf = AppConfig::default();
        conf.app.llm_provider = Some("deepseek".into());
        conf.models.text.model = Some("deepseek-reasoner".into());
        let ep = resolve_text_model(None, &conf);
        assert_eq!(ep.provider, "deepseek");
        assert_eq!(ep.model, "deepseek-reasoner");
    }

    /// 显式 provider 提示（工具箱裸调用）：hint 优先于角色配置
    #[test]
    fn resolve_text_hint_wins_over_role() {
        let mut conf = AppConfig::default();
        conf.models.text.provider = Some("openai".into());
        let ep = resolve_text_model(Some("deepseek"), &conf);
        assert_eq!(ep.provider, "deepseek");
        assert_eq!(ep.model, "deepseek-chat");
    }

    /// 视觉端点：[models.vision].model 覆盖 + key 继承文本模型
    #[test]
    fn resolve_vision_overrides_model_and_inherits_key() {
        let mut conf = AppConfig::default();
        conf.models.text.provider = Some("openai".into());
        conf.models.text.api_key = Some("sk-text".into());
        conf.models.vision.model = Some("glm-4v-flash".into());
        let ep = resolve_vision_model(&conf);
        assert_eq!(ep.provider, "openai");
        assert_eq!(ep.model, "glm-4v-flash");
        assert_eq!(ep.api_key, "sk-text");
    }

    /// 视觉端点：独立 provider 时以其默认配置为基线
    #[test]
    fn resolve_vision_independent_provider() {
        let mut conf = AppConfig::default();
        conf.app.llm_provider = Some("deepseek".into());
        conf.models.vision.provider = Some("openai".into());
        let ep = resolve_vision_model(&conf);
        assert_eq!(ep.provider, "openai");
        assert_eq!(ep.model, "gpt-4o-mini");
    }

    /// 视觉端点：切换 provider 后凭据/端点取新 provider 的标准配置，
    /// 不能沿用文本 provider 的 key（带错 key 调新 provider 必然鉴权失败）
    #[test]
    fn resolve_vision_provider_switch_takes_own_credentials() {
        let mut conf = AppConfig::default();
        conf.app.llm_provider = Some("deepseek".into());
        conf.app.deepseek_api_key = Some("sk-deepseek".into());
        conf.models.text.base_url = Some("http://text-gw/v1".into());
        conf.app.openai_api_key = Some("sk-openai".into());
        conf.app.openai_base_url = Some("http://vision-gw/v1".into());
        conf.models.vision.provider = Some("openai".into());
        let ep = resolve_vision_model(&conf);
        assert_eq!(ep.provider, "openai");
        assert_eq!(ep.api_key, "sk-openai");
        assert_eq!(ep.base_url.as_deref(), Some("http://vision-gw/v1"));
    }
}
