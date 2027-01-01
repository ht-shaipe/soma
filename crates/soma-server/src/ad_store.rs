//! 广告生产工作单存储（SQLite 持久化）
//!
//! 三张表，均沿用 tasks.db 的 JSON blob 模式：
//! - ad_templates  剧本结构模板（含内置 T1 seed）
//! - ad_projects   采集工作单实例
//! - ad_materials  上传素材记录
use lazy_static::lazy_static;
use soma_core::render::{AdPublish, AdRender};
use soma_core::workorder::{
    AdProject, AdSegment, CopyPreset, IndustryPack, ProjectMaterial, ScriptTemplate,
    STATUS_ACCEPTED, STATUS_READY, VALIDATION_REJECT,
};
use std::sync::Mutex;

/// 广告工作单存储的全局句柄
pub struct AdStore {
    conn: Mutex<rusqlite::Connection>,
}

lazy_static! {
    static ref AD_STORE: Mutex<Option<AdStore>> = Mutex::new(None);
}

fn lock_store() -> std::sync::MutexGuard<'static, Option<AdStore>> {
    AD_STORE.lock().unwrap_or_else(|e| {
        log::error!("AD_STORE Mutex 中毒，强制恢复: {}", e);
        e.into_inner()
    })
}

/// 初始化广告工作单存储（WAL 模式），并播种内置 T1 模板
pub fn init_ad_store(db_path: &str) {
    let result = AdStore::new(db_path);
    match result {
        Ok(store) => {
            if let Err(e) = store.seed_builtin_templates() {
                log::error!("内置模板播种失败: {}", e);
            }
            if let Err(e) = store.seed_builtin_industry_packs() {
                log::error!("内置行业包播种失败: {}", e);
            }
            if let Err(e) = store.seed_builtin_copy_presets() {
                log::error!("内置台词库播种失败: {}", e);
            }
            log::info!("广告工作单存储已初始化: {}", db_path);
            *lock_store() = Some(store);
        }
        Err(e) => log::error!("广告工作单存储初始化失败 ({}): {}", db_path, e),
    }
}

fn now_iso() -> String {
    chrono::Utc::now().to_rfc3339()
}

impl AdStore {
    fn new(db_path: &str) -> Result<Self, String> {
        let conn = rusqlite::Connection::open(db_path)
            .map_err(|e| format!("SQLite 打开失败 {}: {}", db_path, e))?;
        conn.execute_batch("PRAGMA journal_mode=WAL; PRAGMA synchronous=NORMAL;")
            .map_err(|e| format!("SQLite PRAGMA 设置失败: {}", e))?;
        conn.execute_batch(
            "CREATE TABLE IF NOT EXISTS ad_templates (
                id TEXT PRIMARY KEY,
                data TEXT NOT NULL,
                updated_at TEXT NOT NULL
            );
            CREATE TABLE IF NOT EXISTS ad_projects (
                id TEXT PRIMARY KEY,
                template_id TEXT NOT NULL,
                status TEXT NOT NULL,
                data TEXT NOT NULL,
                created_at TEXT NOT NULL,
                updated_at TEXT NOT NULL
            );
            CREATE INDEX IF NOT EXISTS idx_ad_projects_updated ON ad_projects(updated_at);
            CREATE TABLE IF NOT EXISTS ad_materials (
                id TEXT PRIMARY KEY,
                project_id TEXT NOT NULL,
                segment_key TEXT NOT NULL,
                slot_code TEXT NOT NULL,
                data TEXT NOT NULL,
                created_at TEXT NOT NULL
            );
            CREATE INDEX IF NOT EXISTS idx_ad_materials_project ON ad_materials(project_id);
            CREATE TABLE IF NOT EXISTS ad_segments (
                id TEXT PRIMARY KEY,
                project_id TEXT NOT NULL,
                segment_key TEXT NOT NULL,
                data TEXT NOT NULL,
                created_at TEXT NOT NULL,
                updated_at TEXT NOT NULL
            );
            CREATE UNIQUE INDEX IF NOT EXISTS idx_ad_segments_project_segment
                ON ad_segments(project_id, segment_key);
            CREATE TABLE IF NOT EXISTS ad_renders (
                id TEXT PRIMARY KEY,
                project_id TEXT NOT NULL,
                status TEXT NOT NULL,
                data TEXT NOT NULL,
                created_at TEXT NOT NULL,
                updated_at TEXT NOT NULL
            );
            CREATE INDEX IF NOT EXISTS idx_ad_renders_project ON ad_renders(project_id);
            CREATE TABLE IF NOT EXISTS ad_reviews (
                id TEXT PRIMARY KEY,
                project_id TEXT NOT NULL,
                run_id TEXT NOT NULL,
                decision TEXT NOT NULL,
                data TEXT NOT NULL,
                created_at TEXT NOT NULL
            );
            CREATE INDEX IF NOT EXISTS idx_ad_reviews_project ON ad_reviews(project_id);
            CREATE TABLE IF NOT EXISTS ad_industry_packs (
                id TEXT PRIMARY KEY,
                data TEXT NOT NULL,
                updated_at TEXT NOT NULL
            );
            CREATE TABLE IF NOT EXISTS ad_cost_ledger (
                id TEXT PRIMARY KEY,
                project_id TEXT NOT NULL,
                run_id TEXT,
                segment_key TEXT,
                item TEXT NOT NULL,
                quantity INTEGER NOT NULL DEFAULT 1,
                unit_cost INTEGER NOT NULL DEFAULT 0,
                total_cost INTEGER NOT NULL DEFAULT 0,
                detail TEXT,
                created_at TEXT NOT NULL
            );
            CREATE INDEX IF NOT EXISTS idx_ad_cost_ledger_project ON ad_cost_ledger(project_id);
            CREATE INDEX IF NOT EXISTS idx_ad_cost_ledger_created ON ad_cost_ledger(created_at);
            CREATE TABLE IF NOT EXISTS ad_publishes (
                id TEXT PRIMARY KEY,
                project_id TEXT NOT NULL,
                run_id TEXT NOT NULL,
                channel TEXT NOT NULL,
                status TEXT NOT NULL,
                data TEXT NOT NULL,
                created_at TEXT NOT NULL,
                updated_at TEXT NOT NULL
            );
            CREATE INDEX IF NOT EXISTS idx_ad_publishes_project ON ad_publishes(project_id);
            CREATE TABLE IF NOT EXISTS ad_copy_presets (
                id TEXT PRIMARY KEY,
                template_id TEXT NOT NULL,
                data TEXT NOT NULL,
                created_at TEXT NOT NULL,
                updated_at TEXT NOT NULL
            );
            CREATE INDEX IF NOT EXISTS idx_ad_copy_presets_template ON ad_copy_presets(template_id);",
        )
        .map_err(|e| format!("SQLite 建表失败: {}", e))?;
        Ok(Self {
            conn: Mutex::new(conn),
        })
    }

    /// 播种内置模板。
    ///
    /// - 首次：直接插入
    /// - 已存在且版本仍是未改动的内置旧版（"1.0.0"）：随代码升级到新版（v3 §8-1 音轨修订）
    /// - 已存在且版本不同（用户改过）：跳过，不覆盖用户改动
    fn seed_builtin_templates(&self) -> Result<(), String> {
        let t1 = soma_core::workorder::t1_product_ad_seed();
        let t7 = soma_core::workorder::t7_store_traffic_seed();
        // T1 v1.2.0（2026-12-31 分镜编排层）：全片视觉基线 / 两章四镜 / continuity 契约链 / shot_no
        // T1 v1.3.0（2026-12-31 镜头逻辑审计）：补 transition_logic 与剪辑标签；①④补口型/去播报腔/产品一致性
        // T1 v1.4.0（2026-12-31 模板集审计）：定位改为「到店体验（实拍体验版）」；加 care_focus 事实字段，
        //   默认台词去面膜硬编码；视频槽 min_duration 对齐渲染口径（ceil(target×0.85)）
        // T1 v1.5.0（2026-12-31 字段口径清理）：pain_scene → pain_point（与 T7 统一）；删未被引用的 promo
        self.seed_template(&t1, Some(&["1.0.0", "1.1.0", "1.2.0", "1.3.0", "1.4.0", "1.5.0", "1.6.0"]))?;
        // T7 v1.4.12（2026-12-29）：全段一致性审计修复——②背景服从[@图1]（去硬编码白台面/瓶群）；
        // ②③④统一主角第一人称自述；③花字去号召化、④补 {cta_type} 花字（号召唯一归属）
        // T7 v1.4.13（2026-12-29）：台词库评审整改——①叙事视角去因果化改体验式表述
        // T7 v1.4.14（2026-12-29）：外部评审整改——pain_point 肩颈酸改洗脸紧绷（品类匹配）；
        //   套3 痛点状态反转改探秘产品好奇（减少状态改善暗示）
        // T7 v1.4.15（2026-12-29）：④加 business_name（optional）+ 花字改 {business_name}；
        //   care_focus 扩到 10 个（前5实物+后5护理，T7/T8/T9 共用）
        // T7 v1.5.0（2026-12-31 分镜编排层）：全片视觉基线 / 两章四镜 / continuity 双向契约 / shot_no
        // T7 v1.6.0（2026-12-31 镜头逻辑审计）：提示词去重风格句；补 transition_logic 与剪辑标签
        // T7 v1.7.0（2026-12-31 模板集审计）：V1/V2 最短素材 3.5→4.3s，与渲染口径 ceil(5×0.85) 对齐
        self.seed_template(
            &t7,
            Some(&[
                "1.0.0", "1.1.0", "1.2.0", "1.3.0", "1.4.0", "1.4.1", "1.4.2", "1.4.3", "1.4.4",
                "1.4.5", "1.4.6", "1.4.7", "1.4.8", "1.4.9", "1.4.10", "1.4.11", "1.4.12", "1.4.13",
                "1.4.14", "1.4.15", "1.5.0", "1.6.0", "1.7.0",
            ]),
        )?;
        // 2026-12-29 内容类型扩展第一批：T8 美肤探店 / T9 产品介绍（首启插入，不改用户版本）
        // 2026-12-30 T8 重命名为 t8_beauty_visit（原 t8_store_visit），加 alias 兼容旧项目
        let t8 = soma_core::workorder::t8_beauty_visit_seed();
        let t9 = soma_core::workorder::t9_product_intro_seed();
        // T8 v1.1.3（2026-12-29）：外部评审整改——套3 去「探底」改友好表述
        // T8 v1.1.4（2026-12-29）：④加 business_name（optional）+ 花字改 {business_name}
        // T8 v1.1.5（2026-12-29）：①时长8→5秒+语速约束+连续动作链+英文反磨皮（与T9①同口径）
        // T8 v2.0.0（2026-12-30）：八段式重构——4段→8段（口播→进店→品质→规范→护理×2→价格→CTA），
        //   每段2-3秒对标参考视频7环节标准模式；新增 quality_claim/treatment_name/price_info 字段；
        //   新增 price_big 花字样式；台词库 3套×8段=24条
        // T8 v2.0.1（2026-12-30）：②段槽位 E1→I1（门头照→前台室内照，AI 拿外景脑补室内
        //   导致场景跳变+店标乱码）；①段招牌文字保护；③段禁文字/UI 负面约束（伪直播界面）；
        //   槽位 label 强化（单品特写/半身特写指引）
        // T8 v2.0.2（2026-12-30）：⑦段槽位 E1→G1（门头照→店内场景照）——价格拆解叙事在店内，门头外景出戏
        // T8 v2.0.3（2026-12-30）：合规整改——⑤⑥改空间/用品展示禁虚构护理操作；台词改探访介绍式不虚构体验；
        //   ⑦价格数字与 {price_info} 严格一致
        // T8 v2.0.4（2026-12-30）：quality_claim 选项精确化（4 个承诺范围明确的选项）+ ③人设去「全程」示例加承诺范围约束
        // T8 v2.0.5（2026-12-30）：⑤⑥段用品意象改美容院化（面霜/精华/按摩膏/美容仪器），禁药瓶药水针管等医疗物品
        // T8 v2.1.0（2026-12-30）：砍⑥段回归 7 段（⑤⑥空镜同质化）；V1 实拍上限 5→10s；旁白预算 14→18 字
        // T8 v2.1.1（2026-12-30）：⑤段加 P1 产品参考照（产品以待用状态出镜，保持③⑤品牌一致性）
        // T8 v2.1.2（2026-12-30）：③⑤段 P1 label 对齐「产品主体照」组——拍摄清单合并上传项，auto_reuse 一次铺两段
        // T8 v2.2.0（2026-12-30）：砍④服务规范段并入⑤价格透明（明码标价语义重叠+同款空镜），结构 7→6 段
        // T8 v2.2.3（2026-12-30）：③产品段改事件镜头（手部入画拿产品翻转展示后放回），
        //   静物摆拍无事件是分镜跳跃感来源之一；升级链补漏 2.2.2
        // T8 v2.2.4（2026-12-30）：②进店段改单事件镜头（缓慢平稳前推靠近前台），
        //   原 prompt 信息过载导致画面晃动、场景跑偏
        // T8 v2.2.5（2026-12-30）：③产品段防手机边框（禁边框包装条款 + 去「抖音/手机」措辞）
        // T8 v2.2.6（2026-12-30）：⑤价格段改事件镜头（手翻多页价目册 + 场景锚定参考图 + 防手机框）
        // T8 v2.2.7（2026-12-31）：⑥CTA 段改半身手势版（腰部以上入画+招手邀请+景别恒定约束，与①区分）
        // T8 v2.2.8（2026-12-31）：①⑥口播去播报腔（时长 3→4s、台词预算放宽、三套口播台词改口语长句、prompt 禁播报腔）
        // T8 v2.3.0（2026-12-31）：段间衔接注入（拼接感整改）——①~⑤段加 continuity_out（本段结束状态），
        //   render_prompt 渲染下一段时自动前置「镜头衔接」承接语；口播 LLM 同步改连续叙述输出
        // T8 v3.0.0（2026-12-31）：分镜编排层——三章六镜 + 全片视觉基线 + continuity_in/out 双向契约；
        //   槽位重排 V1→②（进店跟拍）、新增 V2→④（护理区）；章节化默认台词库（旧套保留可切回）
        // T8 v3.0.1（2026-12-31 模板集审计）：V1 min 2→2.6s、V2 min 2→3.4s，与渲染口径对齐
        // T9 v1.0.1（2026-12-29）：外部评审整改——台词通用化（去瓶装偏向）+ CTA 去重
        // T9 v1.0.2（2026-12-29）：④加 business_name（optional）+ 花字改 {business_name}
        // T9 v1.0.3（2026-12-29）：①加英文反磨皮关键词+强化产品文字约束；③强化弧线环拍轨迹（与②正面推近拉开差异）
        // T9 v1.0.4（2026-12-29）：①时长8→6秒+连续动作链+节奏约束（消除开场拖沓）
        // T9 v1.0.5（2026-12-29）：①语速约束（brisk pace）+产品展示改手指遮挡小字只露Logo
        // T9 v1.1.0（2026-12-31 分镜编排层）：全片视觉基线 / 三章四镜 / continuity 契约链 / shot_no
        // T9 v1.2.0（2026-12-31 镜头逻辑审计）：①瘦身至 290 字（原 468 触发 560 截断）；补 transition_logic
        // T9 v1.3.0（2026-12-31 模板集审计）：定位改为「纯 AI 产品种草（无需实拍）」；视频槽 min 对齐渲染口径
        self.seed_template(&t8, Some(&["1.0.0", "1.1.0", "1.1.1", "1.1.2", "1.1.3", "1.1.4", "1.1.5", "2.0.0", "2.0.1", "2.0.2", "2.0.3", "2.0.4", "2.0.5", "2.1.0", "2.1.1", "2.1.2", "2.2.0", "2.2.1", "2.2.2", "2.2.3", "2.2.4", "2.2.5", "2.2.6", "2.2.7", "2.2.8", "2.3.0", "3.0.0", "3.0.1", "3.1.0"]))?;
        self.seed_template(&t9, Some(&["1.0.0", "1.0.1", "1.0.2", "1.0.3", "1.0.4", "1.0.5", "1.1.0", "1.2.0", "1.3.0", "1.4.0"]))?;
        // 2026-12-31 P1.5：餐饮行业模板（复用四个叙事角色，行业包 restaurant）
        for t in [
            soma_core::workorder::rest_exp_ad_seed(),
            soma_core::workorder::rest_visit_traffic_seed(),
            soma_core::workorder::rest_space_tour_seed(),
            // 2026-12-31 R8D：双菜品变体（一菜一句），新 id 不覆写 R8
            soma_core::workorder::rest_space_tour_duo_seed(),
            // 2026-12-31 R10：蒙太奇多菜快切（复刻 kuku 川菜类参考片），新 id
            soma_core::workorder::rest_dish_montage_seed(),
            soma_core::workorder::rest_info_explain_seed(),
        ] {
            self.seed_template(&t, None)?;
        }
        Ok(())
    }

    /// 通用模板播种：首次插入；`upgrade_from` 列出可升级的旧版本号（未改动的内置旧版随代码升级，不覆盖用户改动版）
    fn seed_template(
        &self,
        t: &ScriptTemplate,
        upgrade_from: Option<&[&str]>,
    ) -> Result<(), String> {
        let conn = self.conn.lock().unwrap_or_else(|e| e.into_inner());
        let existing: Option<String> = conn
            .query_row(
                "SELECT data FROM ad_templates WHERE id = ?1",
                rusqlite::params![t.id],
                |row| row.get::<_, String>(0),
            )
            .map(Some)
            .or_else(|e| match e {
                rusqlite::Error::QueryReturnedNoRows => Ok(None),
                other => Err(other.to_string()),
            })?;
        match existing {
            None => {
                let data = serde_json::to_string(t).map_err(|e| e.to_string())?;
                conn.execute(
                    "INSERT INTO ad_templates (id, data, updated_at) VALUES (?1, ?2, ?3)",
                    rusqlite::params![t.id, data, now_iso()],
                )
                .map_err(|e| e.to_string())?;
                log::info!("内置模板 {} 已播种", t.id);
            }
            Some(data) => {
                let version = serde_json::from_str::<serde_json::Value>(&data)
                    .ok()
                    .and_then(|v| {
                        v.get("version")
                            .and_then(|x| x.as_str())
                            .map(|s| s.to_string())
                    });
                if let Some(old_versions) = upgrade_from {
                    if version
                        .as_deref()
                        .map(|v| old_versions.contains(&v))
                        .unwrap_or(false)
                    {
                        let old = version.clone().unwrap_or_default();
                        let new_data = serde_json::to_string(t).map_err(|e| e.to_string())?;
                        conn.execute(
                            "UPDATE ad_templates SET data = ?1, updated_at = ?2 WHERE id = ?3",
                            rusqlite::params![new_data, now_iso(), t.id],
                        )
                        .map_err(|e| e.to_string())?;
                        log::info!("内置模板 {} 从 {} 升级到 {}", t.id, old, t.version);
                    }
                }
            }
        }
        Ok(())
    }

    /// 播种内置行业包（P1.5）：按 id 插入；已存在但版本不同则覆盖
    /// （2026-12-31 放开：包是纯元数据，不影响已有工作单生成，版本升级随重启生效）
    fn seed_builtin_industry_packs(&self) -> Result<(), String> {
        for p in soma_core::workorder::builtin_industry_packs_seed() {
            let data = serde_json::to_string(&p).map_err(|e| e.to_string())?;
            match self.get_industry_pack(&p.id)? {
                Some(existing) if existing.version == p.version => continue,
                Some(_) => {
                    self.with_conn(|conn| {
                        conn.execute(
                            "UPDATE ad_industry_packs SET data = ?2, updated_at = ?3 WHERE id = ?1",
                            rusqlite::params![p.id, data, now_iso()],
                        )
                        .map_err(|e| e.to_string())?;
                        Ok(())
                    })?;
                    log::info!("内置行业包已升级: {} {}（{}）", p.id, p.version, p.industry);
                }
                None => {
                    self.with_conn(|conn| {
                        conn.execute(
                            "INSERT INTO ad_industry_packs (id, data, updated_at) VALUES (?1, ?2, ?3)",
                            rusqlite::params![p.id, data, now_iso()],
                        )
                        .map_err(|e| e.to_string())?;
                        Ok(())
                    })?;
                    log::info!("内置行业包已播种: {} {}（{}）", p.id, p.version, p.industry);
                }
            }
        }
        Ok(())
    }

    /// 读取行业包
    pub fn get_industry_pack(&self, id: &str) -> Result<Option<IndustryPack>, String> {
        self.with_conn(|conn| {
            let data: Option<String> = conn
                .query_row(
                    "SELECT data FROM ad_industry_packs WHERE id = ?1",
                    rusqlite::params![id],
                    |row| row.get(0),
                )
                .map(Some)
                .or_else(|e| match e {
                    rusqlite::Error::QueryReturnedNoRows => Ok(None),
                    other => Err(other.to_string()),
                })?;
            Ok(data.and_then(|d| serde_json::from_str(&d).ok()))
        })
    }

    /// 行业包列表
    pub fn list_industry_packs(&self) -> Result<Vec<IndustryPack>, String> {
        self.with_conn(|conn| {
            let mut stmt = conn
                .prepare("SELECT data FROM ad_industry_packs ORDER BY id")
                .map_err(|e| e.to_string())?;
            let rows = stmt
                .query_map([], |row| row.get::<_, String>(0))
                .map_err(|e| e.to_string())?;
            Ok(rows
                .flatten()
                .filter_map(|d| serde_json::from_str(&d).ok())
                .collect())
        })
    }

    /// 播种内置台词库（2026-12-29，多模板版；2026-12-31 改为按 id 补种）
    ///
    /// - 逐条按 id 判断：库里没有才插入（保护后台增删改，用户改过的同 id 记录不覆盖）
    /// - 按 id 补种使模板升级能带来新台词套（如 T8 v3 的「章节承接」默认套），
    ///   同时旧套原样保留，运营可切回做对照
    fn seed_builtin_copy_presets(&self) -> Result<(), String> {
        let presets = soma_core::workorder::builtin_copy_presets_seed();
        let mut inserted = 0usize;
        for p in &presets {
            if self.get_copy_preset(&p.id)?.is_some() {
                continue;
            }
            self.save_copy_preset(p)?;
            inserted += 1;
        }
        if inserted > 0 {
            log::info!(
                "内置台词库已补种：{} 套（共 {} 套内置）",
                inserted,
                presets.len()
            );
        }
        self.migrate_t8_v3_preset_quality_line()?;
        self.migrate_t7_t9_copy_lines()?;
        self.migrate_t1_preset_v140()?;
        self.migrate_p0_copy_presets()?;
        self.migrate_rest_v110_copy_presets()?;
        self.purge_legacy_t8_presets()?;
        Ok(())
    }

    /// P0 台词库迁移（2026-12-31）：补充叙事元数据 + 把第一人称体验句改为无体验默认套。
    /// - 元数据按内置 id 覆盖（叙事角色/开头类型/体验要求/适配画面/状态），用户自建套不动
    /// - 文案只替换「逐字段完全等于旧内置原文」的行，用户改过的不动
    fn migrate_p0_copy_presets(&self) -> Result<(), String> {
        type Meta<'a> = (&'a str, &'a str, &'a str, &'a [&'a str]);
        let metas: &[(&str, Meta)] = &[
            ("t1_preset_default", ("experience_ad", "need", "none", &["person_on_camera", "product_closeup"])),
            ("t7_preset_hook_answer", ("visit_traffic", "need", "none", &["person_on_camera"])),
            ("t7_preset_contrast", ("visit_traffic", "curiosity", "none", &["person_on_camera"])),
            ("t7_preset_pain", ("visit_traffic", "detail", "none", &["person_on_camera"])),
            ("t7_preset_store", ("visit_traffic", "scene", "none", &["person_on_camera"])),
            ("t7_preset_overtime", ("visit_traffic", "scene", "real", &["person_on_camera"])),
            ("t8_preset_avoid_pitfalls_v3", ("space_tour", "detail", "none", &["space", "product_closeup"])),
            ("t9_preset_intro_default", ("info_explain", "need", "none", &["product_closeup"])),
            ("t9_preset_intro_trial", ("info_explain", "detail", "none", &["product_closeup", "person_on_camera"])),
            ("t9_preset_intro_pick", ("info_explain", "curiosity", "none", &["product_closeup"])),
        ];
        // (copy_key, 旧值候选, 新值)
        let lines: &[(&str, &[&str], &str)] = &[
            ("pain_hook", &["{pain_scene}？最近在试{product_name}，说说感受。", "{pain_point}？最近在试{product_name}，说说感受。", "{pain_scene}？先了解下{product_name}，看看合不合适。"], "{pain_point}？先了解下{product_name}，看看合不合适。"),
            ("experience_copy", &["用下来和说的差不多，日常用着挺顺手。"], "用的时候按说明来就行，不需要太复杂的步骤。"),
            ("friend_hook", &["你最近状态咋这么好？"], "想找地方护理，有推荐吗？"),
            ("friend_hook", &["最近怎么一点都不累？"], "你刚才拿的是什么？"),
            ("lead_reply", &["一直在用{product_name}，{care_focus}。"], "可以看看{product_name}，{care_focus}。"),
            ("lead_reply", &["最近在用{product_name}，{care_focus}。"], "最近在了解{product_name}，{care_focus}。"),
            ("lead_reply", &["最近也在用{product_name}，{care_focus}。"], "最近在了解的{product_name}，{care_focus}。"),
            ("lead_reply", &["去店里用{product_name}，{care_focus}。"], "去店里了解{product_name}，{care_focus}。"),
            ("lead_reply", &["睡前{product_name}伺候，{care_focus}。"], "下班也在用{product_name}，{care_focus}。"),
            ("product_pitch", &["回购的第二瓶，{care_focus}。"], "它主打的正是{care_focus}。"),
            ("product_pitch", &["日常就靠它，{care_focus}。"], "它主打{care_focus}，适合日常。"),
            ("product_pitch", &["用了这么久，{care_focus}。"], "它主打{care_focus}。"),
            ("product_pitch", &["用下来{care_focus}，挺舒服。"], "主打{care_focus}，质地看着清爽。"),
            ("store_guide", &["有不清楚的，现场顾问会耐心答疑。"], "不清楚的，现场顾问会耐心答疑。"),
            ("store_guide", &["第一次来，也能先体验再决定。"], "第一次来也能先体验再决定。"),
            ("product_hook", &["最近在用的{product_name}，说说感受。"], "最近关注的{product_name}，说说它的情况。"),
            ("product_hook", &["这瓶{product_name}，我用了挺久。"], "这瓶{product_name}，先看看它的信息。"),
            ("product_scene", &["放在洗漱台上，顺手就拿。"], "放在洗漱台上，早晚都方便。"),
            ("cta_copy", &["用着顺手，想试同款{cta_type}就行。"], "想试同款的{cta_type}就行。"),
            ("cta_copy", &["心动的，{cta_type}了解下。"], "想试试的，{cta_type}了解下。"),
            ("price_pitch", &["护理区也看了，说下价格。"], "这次价格{price_info}。"),
        ];
        for (id, (narrative, hook, evidence, visuals)) in metas {
            if let Some(mut p) = self.get_copy_preset(id)? {
                let mut changed = false;
                if p.narrative_type.as_deref() != Some(*narrative) {
                    p.narrative_type = Some((*narrative).to_string());
                    changed = true;
                }
                if p.hook_type.as_deref() != Some(*hook) {
                    p.hook_type = Some((*hook).to_string());
                    changed = true;
                }
                if p.evidence_policy != *evidence {
                    p.evidence_policy = (*evidence).to_string();
                    changed = true;
                }
                if p.status != "active" {
                    p.status = "active".to_string();
                    changed = true;
                }
                let want: Vec<String> = visuals.iter().map(|v| v.to_string()).collect();
                if p.visual_requirements != want {
                    p.visual_requirements = want;
                    changed = true;
                }
                for (key, olds, new) in lines {
                    if let Some(cur) = p.values.get(*key) {
                        if olds.iter().any(|o| o == cur) && cur != new {
                            p.values.insert((*key).to_string(), (*new).to_string());
                            changed = true;
                        }
                    }
                }
                if changed {
                    p.updated_at = now_iso();
                    self.save_copy_preset(&p)?;
                }
            }
        }
        Ok(())
    }

    /// 餐饮台词库迁移（2026-12-31 R10 收尾整改）：
    /// - cta_copy 短句化：「想X的{cta_type}就行」拼餐饮短选项会语病，改为「想X就{cta_type}」
    /// - price_pitch 口径修正：「这次价格{price_info}」遇长事实会渲出病句，改为「{price_info}，明码标价」
    /// - spread_copy 服务承诺规避：「随便点」改「看着就丰盛」
    /// 只替换「逐字段完全等于旧内置原文」的行，用户改过的不动（与 migrate_p0_copy_presets 同规）。
    fn migrate_rest_v110_copy_presets(&self) -> Result<(), String> {
        // (preset_id, [(copy_key, 旧值候选, 新值)])
        let table: &[(&str, &[(&str, &[&str], &str)])] = &[
            ("rest_exp_default", &[("cta_copy", &["想试的{cta_type}就行，到店还能看看菜单。"], "想试就{cta_type}，到店看看菜单。")]),
            ("rest_exp_curiosity", &[("cta_copy", &["想试的{cta_type}就行，到店还能看看菜单。"], "想试就{cta_type}，到店看看菜单。")]),
            ("rest_visit_need", &[("cta_copy", &["想试的{cta_type}就行。"], "想试就{cta_type}。")]),
            ("rest_visit_curiosity", &[("cta_copy", &["想试的{cta_type}就行。"], "想试就{cta_type}。")]),
            ("rest_tour_detail", &[
                ("price_pitch", &["这次价格{price_info}。"], "{price_info}，明码标价。"),
                ("cta_copy", &["想了解的{cta_type}就行。"], "想吃就{cta_type}。"),
            ]),
            ("rest_tour_curiosity", &[
                ("price_pitch", &["这次价格{price_info}。"], "{price_info}，明码标价。"),
                ("cta_copy", &["想了解的{cta_type}就行。"], "想吃就{cta_type}。"),
            ]),
            ("rest_duo_detail", &[
                ("price_pitch", &["这次价格{price_info}。"], "{price_info}，明码标价。"),
                ("cta_copy", &["想了解的{cta_type}就行。"], "想吃就{cta_type}。"),
            ]),
            ("rest_duo_curiosity", &[
                ("price_pitch", &["这次价格{price_info}。"], "{price_info}，明码标价。"),
                ("cta_copy", &["想了解的{cta_type}就行。"], "想吃就{cta_type}。"),
            ]),
            ("rest_info_need", &[("cta_copy", &["想试的{cta_type}就行。"], "想尝就{cta_type}。")]),
            ("rest_info_detail", &[("cta_copy", &["想试的{cta_type}就行。"], "想尝就{cta_type}。")]),
            ("rest_montage_detail", &[
                ("cta_copy", &["想吃的{cta_type}就行。"], "想吃就{cta_type}。"),
                ("spread_copy", &["一桌硬菜，随便点。"], "一桌硬菜，看着就丰盛。"),
            ]),
            ("rest_montage_curiosity", &[
                ("cta_copy", &["想吃的{cta_type}就行。"], "想吃就{cta_type}。"),
                ("spread_copy", &["一桌硬菜，随便点。"], "一桌硬菜，看着就丰盛。"),
            ]),
        ];
        for (id, lines) in table {
            if let Some(mut p) = self.get_copy_preset(id)? {
                let mut changed = false;
                for (key, olds, new) in *lines {
                    if let Some(cur) = p.values.get(*key) {
                        if olds.iter().any(|o| o == cur) && cur != *new {
                            p.values.insert((*key).to_string(), (*new).to_string());
                            changed = true;
                        }
                    }
                }
                if changed {
                    p.updated_at = now_iso();
                    self.save_copy_preset(&p)?;
                }
            }
        }
        Ok(())
    }

    /// 删除 T8 旧台词库（2026-12-31 模板集审计，用户确认可删）：
    /// 当前模板 3 套 v2「未适配章节承接」+ 改名前的 t8_store_visit 3 套遗留数据。
    /// 台词库只影响开单默认套与运营切换，删除不影响已有工作单的 copy_values。
    fn purge_legacy_t8_presets(&self) -> Result<(), String> {
        let legacy: &[&str] = &[
            "t8_preset_avoid_pitfalls",
            "t8_preset_price_hook",
            "t8_preset_experience",
            "t8_preset_visit_default",
            "t8_preset_visit_cozy",
            "t8_preset_visit_pro",
        ];
        for id in legacy {
            if self.delete_copy_preset(id)? {
                log::info!("已删除旧台词库 {}", id);
            }
        }
        Ok(())
    }

    /// T1 默认台词库修正（2026-12-31 模板集审计）：产品/体验句去掉面膜硬编码，
    /// 产品句改用 `{care_focus}`；只改完全匹配旧内置原文的行。
    fn migrate_t1_preset_v140(&self) -> Result<(), String> {
        for mut p in self.list_copy_presets("t1_product_ad")? {
            let mut changed = false;
            let pairs: &[(&str, &str, &str)] = &[
                ("product_pitch", "这瓶{product_name}，膜布服帖，精华不黏腻。", "就是它，{care_focus}。"),
                ("experience_copy", "敷的时候服帖，揭下来脸上水润，第二天上妆更服帖。", "用下来和说的差不多，日常用着挺顺手。"),
            ];
            for (k, old, new) in pairs {
                if p.values.get(*k).map(|v| v.as_str()) == Some(*old) {
                    p.values.insert((*k).to_string(), (*new).to_string());
                    changed = true;
                }
            }
            if changed {
                p.updated_at = now_iso();
                self.save_copy_preset(&p)?;
                log::info!("T1 台词库 {} 已去面膜硬编码（v1.4.0）", p.id);
            }
        }
        Ok(())
    }

    /// 台词库批量定点修正（2026-12-31 镜头逻辑审计）：T7/T9 的台词库改为
    /// 「不重复产品名 + ③内容/④CTA 功能分离」。只替换**逐字段完全等于旧内置原文**的行，
    /// 用户改过的行不动；旧套 id 不变，避免开单默认套漂移。
    fn migrate_t7_t9_copy_lines(&self) -> Result<(), String> {
        type Line<'a> = (&'a str, &'a str, &'a str);
        let t7: &[Line] = &[
            ("product_pitch", "这瓶{product_name}，{care_focus}。", "就是这瓶，{care_focus}。"),
            ("store_guide", "不知道怎么选，先让顾问介绍下。", "店里有顾问一对一，教你怎么选。"),
            ("product_pitch", "回购的{product_name}，{care_focus}。", "回购的第二瓶，{care_focus}。"),
            ("store_guide", "不用只看视频，感兴趣能现场体验。", "店里能上手试，顾问会讲清用法。"),
            ("product_pitch", "日常用{product_name}，{care_focus}。", "日常就靠它，{care_focus}。"),
            ("store_guide", "想试的话，现场顾问会耐心教。", "不清楚的，现场顾问会耐心答疑。"),
            ("friend_hook", "你最近怎么老往这家店跑？", "咋老往这家店跑？"),
            ("product_pitch", "店里的{product_name}，{care_focus}。", "店里同款，{care_focus}。"),
            ("friend_hook", "你最近天天加班咋不显累？", "天天加班咋不显累？"),
            ("product_pitch", "我常备{product_name}，{care_focus}。", "外出也带着它，{care_focus}。"),
            ("product_pitch", "外出必带{product_name}，{care_focus}。", "外出也带着它，{care_focus}。"),
        ];
        let t9: &[Line] = &[
            ("product_pitch", "这个{product_name}，{care_focus}。", "就是它，{care_focus}。"),
            // 上一版迁移曾把 T9 误套成 T7 的「就是这瓶」，这里纠正（仅 T9 模板内生效）
            ("product_pitch", "就是这瓶，{care_focus}。", "就是它，{care_focus}。"),
            ("product_scene", "日常都用得上，很省心。", "早晚洗漱都用得上，很省心。"),
            ("cta_copy", "想试同款的，{cta_type}就行。", "用着顺手，想试同款{cta_type}就行。"),
            ("product_hook", "这个{product_name}，最近在用。", "这瓶{product_name}，我用了挺久。"),
            ("product_pitch", "{product_name}，{care_focus}。", "用了这么久，{care_focus}。"),
            ("product_scene", "放在手边，顺手就用。", "放在洗漱台上，顺手就拿。"),
            ("cta_copy", "心动的，{cta_type}就行。", "想试试的，{cta_type}了解下。"),
            ("product_scene", "日常用起来，简单不费事。", "日常早晚用，简单不费事。"),
            ("cta_copy", "感兴趣的，{cta_type}吧。", "感兴趣的，{cta_type}了解。"),
        ];
        for (tid, pairs) in [("t7_store_traffic", t7), ("t9_product_intro", t9)] {
            for mut p in self.list_copy_presets(tid)? {
                let mut changed = false;
                for (key, old, new) in pairs {
                    if p.values.get(*key).map(|v| v.as_str()) == Some(*old) {
                        p.values.insert((*key).to_string(), (*new).to_string());
                        changed = true;
                    }
                }
                if changed {
                    p.updated_at = now_iso();
                    self.save_copy_preset(&p)?;
                    log::info!("台词库 {}（{}）已按镜头逻辑审计修正", p.id, tid);
                }
            }
        }
        Ok(())
    }

    /// 台词库定点修正（2026-12-31）：T8 v3 默认套 `quality_pitch` 原文
    /// 「环境不错，用品也是{quality_claim}。」在事实值为「用品独立包装」时渲染成
    /// 「用品也是用品独立包装」重复病句。只匹配这条**确切原文**才改，不碰用户改过的版本。
    fn migrate_t8_v3_preset_quality_line(&self) -> Result<(), String> {
        const PID: &str = "t8_preset_avoid_pitfalls_v3";
        const OLD: &str = "环境不错，用品也是{quality_claim}。";
        const NEW: &str = "环境不错，{quality_claim}，细节到位。";
        if let Some(mut p) = self.get_copy_preset(PID)? {
            if p.values.get("quality_pitch").map(|v| v.as_str()) == Some(OLD) {
                p.values.insert("quality_pitch".to_string(), NEW.to_string());
                p.updated_at = now_iso();
                self.save_copy_preset(&p)?;
                log::info!("内置台词库 {} 已修正 quality_pitch 重复病句", PID);
            }
            // 同批修正：④ 段原文「护理区干净，{treatment_name}用品摆得整齐。」在长项目名下会
            // 挤爆 18 字预算，且与⑤「看完环境…说下价格」形成两次价格预告。改成「也专业」收尾。
            const OLD_T: &str = "护理区干净，{treatment_name}用品摆得整齐。";
            const NEW_T: &str = "护理区干净，{treatment_name}也专业。";
            if p.values.get("treatment_desc1").map(|v| v.as_str()) == Some(OLD_T) {
                p.values.insert("treatment_desc1".to_string(), NEW_T.to_string());
                p.updated_at = now_iso();
                self.save_copy_preset(&p)?;
                log::info!("内置台词库 {} 已修正 treatment_desc1 收尾（避免与⑤重复预告价格）", PID);
            }
            // 同批修正：⑤ 原文「看完环境和用品，说下价格。」承接不到④（护理区），
            // 改为「护理区也看了，说下价格。」让④→⑤有明确话头，且同字数（12）。
            const OLD_P: &str = "看完环境和用品，说下价格。";
            const NEW_P: &str = "护理区也看了，说下价格。";
            if p.values.get("price_pitch").map(|v| v.as_str()) == Some(OLD_P) {
                p.values.insert("price_pitch".to_string(), NEW_P.to_string());
                p.updated_at = now_iso();
                self.save_copy_preset(&p)?;
                log::info!("内置台词库 {} 已修正 price_pitch 承接（④护理区→⑤价格）", PID);
            }
        }
        Ok(())
    }

    fn with_conn<T>(
        &self,
        f: impl FnOnce(&rusqlite::Connection) -> Result<T, String>,
    ) -> Result<T, String> {
        let conn = self.conn.lock().unwrap_or_else(|e| {
            log::error!("AdStore conn Mutex 中毒，强制恢复: {}", e);
            e.into_inner()
        });
        f(&conn)
    }

    // ===== 模板 =====

    pub fn list_templates(&self) -> Result<Vec<ScriptTemplate>, String> {
        self.with_conn(|conn| {
            let mut stmt = conn
                .prepare("SELECT data FROM ad_templates ORDER BY id")
                .map_err(|e| e.to_string())?;
            let rows = stmt
                .query_map([], |row| row.get::<_, String>(0))
                .map_err(|e| e.to_string())?;
            let mut list = Vec::new();
            for data in rows.flatten() {
                match serde_json::from_str::<ScriptTemplate>(&data) {
                    Ok(t) => list.push(t),
                    Err(e) => log::error!("模板反序列化失败: {}", e),
                }
            }
            Ok(list)
        })
    }

    pub fn get_template(&self, id: &str) -> Result<Option<ScriptTemplate>, String> {
        // 旧 id → 新 id 别名映射（向后兼容已有项目）
        // 重命名后旧项目 template_id 仍指向旧 id，这里自动转成新 id 查询
        let resolved = resolve_template_alias(id);
        self.with_conn(|conn| {
            let data: Option<String> = conn
                .query_row(
                    "SELECT data FROM ad_templates WHERE id = ?1",
                    rusqlite::params![resolved],
                    |row| row.get(0),
                )
                .map(Some)
                .or_else(|e| match e {
                    rusqlite::Error::QueryReturnedNoRows => Ok(None),
                    other => Err(other.to_string()),
                })?;
            Ok(data.and_then(|d| serde_json::from_str(&d).ok()))
        })
    }

    // ===== 台词库（2026-12-29）=====

    /// 列台词库：按模板过滤（template_id 为空则返回全部），sort_order 升序
    pub fn list_copy_presets(&self, template_id: &str) -> Result<Vec<CopyPreset>, String> {
        // alias 兼容：旧项目 template_id 可能是旧 id，转成新 id 查
        let resolved = resolve_template_alias(template_id);
        let mut list = self.with_conn(|conn| {
            let (sql, params): (&str, Vec<String>) = if resolved.is_empty() {
                ("SELECT data FROM ad_copy_presets", vec![])
            } else {
                (
                    "SELECT data FROM ad_copy_presets WHERE template_id = ?1",
                    vec![resolved.to_string()],
                )
            };
            let mut stmt = conn.prepare(sql).map_err(|e| e.to_string())?;
            let rows = if params.is_empty() {
                stmt.query_map([], |row| row.get::<_, String>(0))
                    .map_err(|e| e.to_string())?
                    .filter_map(|r| r.ok())
                    .collect::<Vec<_>>()
            } else {
                stmt.query_map(rusqlite::params![params[0]], |row| row.get::<_, String>(0))
                    .map_err(|e| e.to_string())?
                    .filter_map(|r| r.ok())
                    .collect::<Vec<_>>()
            };
            let mut v = Vec::new();
            for data in rows {
                match serde_json::from_str::<CopyPreset>(&data) {
                    Ok(p) => v.push(p),
                    Err(e) => log::error!("台词库反序列化失败: {}", e),
                }
            }
            Ok(v)
        })?;
        list.sort_by(|a, b| {
            (a.sort_order, &a.created_at, &a.id).cmp(&(b.sort_order, &b.created_at, &b.id))
        });
        Ok(list)
    }

    pub fn get_copy_preset(&self, id: &str) -> Result<Option<CopyPreset>, String> {
        self.with_conn(|conn| {
            let data: Option<String> = conn
                .query_row(
                    "SELECT data FROM ad_copy_presets WHERE id = ?1",
                    rusqlite::params![id],
                    |row| row.get(0),
                )
                .map(Some)
                .or_else(|e| match e {
                    rusqlite::Error::QueryReturnedNoRows => Ok(None),
                    other => Err(other.to_string()),
                })?;
            Ok(data.and_then(|d| serde_json::from_str(&d).ok()))
        })
    }

    /// 保存台词库（新增/更新）：同模板默认套互斥——设 is_default 时清掉其他套的默认标记
    pub fn save_copy_preset(&self, p: &CopyPreset) -> Result<CopyPreset, String> {
        let mut saved = p.clone();
        let now = now_iso();
        if saved.created_at.is_empty() {
            saved.created_at = now.clone();
        }
        saved.updated_at = now.clone();
        let data = serde_json::to_string(&saved).map_err(|e| e.to_string())?;
        self.with_conn(|conn| {
            if saved.is_default {
                let others: Vec<(String, String)> = {
                    let mut stmt = conn
                        .prepare(
                            "SELECT id, data FROM ad_copy_presets WHERE template_id = ?1 AND id != ?2",
                        )
                        .map_err(|e| e.to_string())?;
                    let rows = stmt
                        .query_map(rusqlite::params![saved.template_id, saved.id], |row| {
                            Ok((row.get::<_, String>(0)?, row.get::<_, String>(1)?))
                        })
                        .map_err(|e| e.to_string())?;
                    rows.filter_map(|r| r.ok()).collect()
                };
                for (oid, odata) in others {
                    if let Ok(mut other) = serde_json::from_str::<CopyPreset>(&odata) {
                        if other.is_default {
                            other.is_default = false;
                            other.updated_at = now.clone();
                            let d = serde_json::to_string(&other).map_err(|e| e.to_string())?;
                            conn.execute(
                                "UPDATE ad_copy_presets SET data = ?1, updated_at = ?2 WHERE id = ?3",
                                rusqlite::params![d, now, oid],
                            )
                            .map_err(|e| e.to_string())?;
                        }
                    }
                }
            }
            conn.execute(
                "INSERT INTO ad_copy_presets (id, template_id, data, created_at, updated_at)
                 VALUES (?1, ?2, ?3, ?4, ?5)
                 ON CONFLICT(id) DO UPDATE SET template_id = ?2, data = ?3, updated_at = ?5",
                rusqlite::params![
                    saved.id,
                    saved.template_id,
                    data,
                    saved.created_at,
                    saved.updated_at
                ],
            )
            .map_err(|e| e.to_string())?;
            Ok(())
        })?;
        Ok(saved)
    }

    pub fn delete_copy_preset(&self, id: &str) -> Result<bool, String> {
        self.with_conn(|conn| {
            let n = conn
                .execute(
                    "DELETE FROM ad_copy_presets WHERE id = ?1",
                    rusqlite::params![id],
                )
                .map_err(|e| e.to_string())?;
            Ok(n > 0)
        })
    }

    // ===== 工作单 =====

    pub fn create_project(&self, mut project: AdProject) -> Result<AdProject, String> {
        project.created_at = now_iso();
        project.updated_at = project.created_at.clone();
        let data = serde_json::to_string(&project).map_err(|e| e.to_string())?;
        self.with_conn(|conn| {
            conn.execute(
                "INSERT INTO ad_projects (id, template_id, status, data, created_at, updated_at) VALUES (?1, ?2, ?3, ?4, ?5, ?6)",
                rusqlite::params![project.id, project.template_id, project.status, data, project.created_at, project.updated_at],
            )
            .map_err(|e| e.to_string())?;
            Ok(project)
        })
    }

    pub fn get_project(&self, id: &str) -> Result<Option<AdProject>, String> {
        self.with_conn(|conn| {
            let data: Option<String> = conn
                .query_row(
                    "SELECT data FROM ad_projects WHERE id = ?1",
                    rusqlite::params![id],
                    |row| row.get(0),
                )
                .map(Some)
                .or_else(|e| match e {
                    rusqlite::Error::QueryReturnedNoRows => Ok(None),
                    other => Err(other.to_string()),
                })?;
            Ok(data.and_then(|d| serde_json::from_str(&d).ok()))
        })
    }

    pub fn list_projects(&self) -> Result<Vec<AdProject>, String> {
        self.with_conn(|conn| {
            let mut stmt = conn
                .prepare("SELECT data FROM ad_projects ORDER BY updated_at DESC")
                .map_err(|e| e.to_string())?;
            let rows = stmt
                .query_map([], |row| row.get::<_, String>(0))
                .map_err(|e| e.to_string())?;
            let mut list = Vec::new();
            for data in rows.flatten() {
                match serde_json::from_str::<AdProject>(&data) {
                    Ok(p) => list.push(p),
                    Err(e) => log::error!("工作单反序列化失败: {}", e),
                }
            }
            Ok(list)
        })
    }

    /// 更新工作单（事实字段/文案/状态），自动刷新 updated_at
    pub fn update_project(&self, project: &AdProject) -> Result<(), String> {
        let mut p = project.clone();
        p.updated_at = now_iso();
        let data = serde_json::to_string(&p).map_err(|e| e.to_string())?;
        self.with_conn(|conn| {
            conn.execute(
                "UPDATE ad_projects SET data = ?1, status = ?2, updated_at = ?3 WHERE id = ?4",
                rusqlite::params![data, p.status, p.updated_at, p.id],
            )
            .map_err(|e| e.to_string())?;
            Ok(())
        })
    }

    pub fn delete_project(&self, id: &str) -> Result<bool, String> {
        self.with_conn(|conn| {
            for table in ["ad_materials", "ad_segments", "ad_renders", "ad_reviews"] {
                conn.execute(
                    &format!("DELETE FROM {} WHERE project_id = ?1", table),
                    rusqlite::params![id],
                )
                .map_err(|e| e.to_string())?;
            }
            let n = conn
                .execute(
                    "DELETE FROM ad_projects WHERE id = ?1",
                    rusqlite::params![id],
                )
                .map_err(|e| e.to_string())?;
            Ok(n > 0)
        })
    }

    // ===== 素材 =====

    pub fn insert_material(
        &self,
        mut material: ProjectMaterial,
    ) -> Result<ProjectMaterial, String> {
        material.created_at = now_iso();
        let data = serde_json::to_string(&material).map_err(|e| e.to_string())?;
        self.with_conn(|conn| {
            conn.execute(
                "INSERT INTO ad_materials (id, project_id, segment_key, slot_code, data, created_at) VALUES (?1, ?2, ?3, ?4, ?5, ?6)",
                rusqlite::params![material.id, material.project_id, material.segment_key, material.slot_code, data, material.created_at],
            )
            .map_err(|e| e.to_string())?;
            Ok(material)
        })
    }

    pub fn list_materials(&self, project_id: &str) -> Result<Vec<ProjectMaterial>, String> {
        self.with_conn(|conn| {
            let mut stmt = conn
                .prepare("SELECT data FROM ad_materials WHERE project_id = ?1 ORDER BY created_at")
                .map_err(|e| e.to_string())?;
            let rows = stmt
                .query_map(rusqlite::params![project_id], |row| row.get::<_, String>(0))
                .map_err(|e| e.to_string())?;
            let mut list = Vec::new();
            for data in rows.flatten() {
                match serde_json::from_str::<ProjectMaterial>(&data) {
                    Ok(m) => list.push(m),
                    Err(e) => log::error!("素材记录反序列化失败: {}", e),
                }
            }
            Ok(list)
        })
    }

    pub fn get_material(&self, id: &str) -> Result<Option<ProjectMaterial>, String> {
        self.with_conn(|conn| {
            let data: Option<String> = conn
                .query_row(
                    "SELECT data FROM ad_materials WHERE id = ?1",
                    rusqlite::params![id],
                    |row| row.get(0),
                )
                .map(Some)
                .or_else(|e| match e {
                    rusqlite::Error::QueryReturnedNoRows => Ok(None),
                    other => Err(other.to_string()),
                })?;
            Ok(data.and_then(|d| serde_json::from_str(&d).ok()))
        })
    }

    pub fn delete_material(&self, id: &str) -> Result<Option<ProjectMaterial>, String> {
        let material = self.get_material(id)?;
        if material.is_some() {
            self.with_conn(|conn| {
                conn.execute(
                    "DELETE FROM ad_materials WHERE id = ?1",
                    rusqlite::params![id],
                )
                .map_err(|e| e.to_string())?;
                Ok(())
            })?;
        }
        Ok(material)
    }

    pub fn update_material(&self, material: &ProjectMaterial) -> Result<(), String> {
        let data = serde_json::to_string(material).map_err(|e| e.to_string())?;
        self.with_conn(|conn| {
            conn.execute(
                "UPDATE ad_materials SET data = ?1 WHERE id = ?2",
                rusqlite::params![data, material.id],
            )
            .map_err(|e| e.to_string())?;
            Ok(())
        })
    }

    // ===== 分镜段（M2：AI 段生成 / 实拍段绑定） =====

    pub fn get_segment(
        &self,
        project_id: &str,
        segment_key: &str,
    ) -> Result<Option<AdSegment>, String> {
        self.with_conn(|conn| {
            let data: Option<String> = conn
                .query_row(
                    "SELECT data FROM ad_segments WHERE project_id = ?1 AND segment_key = ?2",
                    rusqlite::params![project_id, segment_key],
                    |row| row.get(0),
                )
                .map(Some)
                .or_else(|e| match e {
                    rusqlite::Error::QueryReturnedNoRows => Ok(None),
                    other => Err(other.to_string()),
                })?;
            Ok(data.and_then(|d| serde_json::from_str(&d).ok()))
        })
    }

    pub fn list_segments(&self, project_id: &str) -> Result<Vec<AdSegment>, String> {
        self.with_conn(|conn| {
            let mut stmt = conn
                .prepare("SELECT data FROM ad_segments WHERE project_id = ?1 ORDER BY created_at")
                .map_err(|e| e.to_string())?;
            let rows = stmt
                .query_map(rusqlite::params![project_id], |row| row.get::<_, String>(0))
                .map_err(|e| e.to_string())?;
            let mut list = Vec::new();
            for data in rows.flatten() {
                match serde_json::from_str::<AdSegment>(&data) {
                    Ok(s) => list.push(s),
                    Err(e) => log::error!("分镜段记录反序列化失败: {}", e),
                }
            }
            Ok(list)
        })
    }

    /// 插入或更新分镜段（唯一索引 project_id+segment_key，单段重生成是更新而非追加）
    pub fn upsert_segment(&self, seg: &AdSegment) -> Result<(), String> {
        let data = serde_json::to_string(seg).map_err(|e| e.to_string())?;
        self.with_conn(|conn| {
            conn.execute(
                "INSERT INTO ad_segments (id, project_id, segment_key, data, created_at, updated_at) \
                 VALUES (?1, ?2, ?3, ?4, ?5, ?6) \
                 ON CONFLICT(project_id, segment_key) DO UPDATE SET data = excluded.data, updated_at = excluded.updated_at",
                rusqlite::params![seg.id, seg.project_id, seg.segment_key, data, seg.created_at, seg.updated_at],
            )
            .map_err(|e| e.to_string())?;
            Ok(())
        })
    }

    // ===== 渲染批次（M3） =====

    /// 插入渲染批次（run_id 为主键）
    pub fn insert_render(&self, render: &AdRender) -> Result<(), String> {
        let data = serde_json::to_string(render).map_err(|e| e.to_string())?;
        self.with_conn(|conn| {
            conn.execute(
                "INSERT INTO ad_renders (id, project_id, status, data, created_at, updated_at) VALUES (?1, ?2, ?3, ?4, ?5, ?6)",
                rusqlite::params![
                    render.id,
                    render.project_id,
                    render.status,
                    data,
                    render.created_at,
                    render.updated_at
                ],
            )
            .map_err(|e| e.to_string())?;
            Ok(())
        })
    }

    /// 更新渲染批次（状态/阶段/进度/QC/失败原因），自动刷新 updated_at
    pub fn update_render(&self, render: &AdRender) -> Result<(), String> {
        let mut r = render.clone();
        r.updated_at = now_iso();
        let data = serde_json::to_string(&r).map_err(|e| e.to_string())?;
        self.with_conn(|conn| {
            conn.execute(
                "UPDATE ad_renders SET status = ?1, data = ?2, updated_at = ?3 WHERE id = ?4",
                rusqlite::params![r.status, data, r.updated_at, r.id],
            )
            .map_err(|e| e.to_string())?;
            Ok(())
        })
    }

    /// 读取渲染批次
    pub fn get_render(&self, id: &str) -> Result<Option<AdRender>, String> {
        self.with_conn(|conn| {
            let data: Option<String> = conn
                .query_row(
                    "SELECT data FROM ad_renders WHERE id = ?1",
                    rusqlite::params![id],
                    |row| row.get(0),
                )
                .map(Some)
                .or_else(|e| match e {
                    rusqlite::Error::QueryReturnedNoRows => Ok(None),
                    other => Err(other.to_string()),
                })?;
            Ok(data.and_then(|d| serde_json::from_str(&d).ok()))
        })
    }

    /// 工作单的渲染批次列表（新 → 旧）
    pub fn list_renders(&self, project_id: &str) -> Result<Vec<AdRender>, String> {
        self.with_conn(|conn| {
            let mut stmt = conn
                .prepare(
                    "SELECT data FROM ad_renders WHERE project_id = ?1 ORDER BY created_at DESC",
                )
                .map_err(|e| e.to_string())?;
            let rows = stmt
                .query_map(rusqlite::params![project_id], |row| row.get::<_, String>(0))
                .map_err(|e| e.to_string())?;
            let mut list = Vec::new();
            for data in rows.flatten() {
                match serde_json::from_str::<AdRender>(&data) {
                    Ok(r) => list.push(r),
                    Err(e) => log::error!("渲染批次反序列化失败: {}", e),
                }
            }
            Ok(list)
        })
    }

    /// 工作单仍在渲染中的批次（用于防重复发起）
    pub fn active_render(&self, project_id: &str) -> Result<Option<AdRender>, String> {
        Ok(self.list_renders(project_id)?.into_iter().find(|r| {
            r.status == soma_core::render::RENDER_STATUS_QUEUED
                || r.status == soma_core::render::RENDER_STATUS_RENDERING
        }))
    }

    // ===== 验收记录（M3 双签） =====

    /// 插入验收记录
    pub fn insert_review(&self, review: &soma_core::render::AdReview) -> Result<(), String> {
        let data = serde_json::to_string(review).map_err(|e| e.to_string())?;
        self.with_conn(|conn| {
            conn.execute(
                "INSERT INTO ad_reviews (id, project_id, run_id, decision, data, created_at) VALUES (?1, ?2, ?3, ?4, ?5, ?6)",
                rusqlite::params![
                    review.id,
                    review.project_id,
                    review.run_id,
                    review.decision,
                    data,
                    review.created_at
                ],
            )
            .map_err(|e| e.to_string())?;
            Ok(())
        })
    }

    /// 工作单的验收记录（新 → 旧）
    pub fn list_reviews(
        &self,
        project_id: &str,
    ) -> Result<Vec<soma_core::render::AdReview>, String> {
        self.with_conn(|conn| {
            let mut stmt = conn
                .prepare(
                    "SELECT data FROM ad_reviews WHERE project_id = ?1 ORDER BY created_at DESC",
                )
                .map_err(|e| e.to_string())?;
            let rows = stmt
                .query_map(rusqlite::params![project_id], |row| row.get::<_, String>(0))
                .map_err(|e| e.to_string())?;
            let mut list = Vec::new();
            for data in rows.flatten() {
                match serde_json::from_str::<soma_core::render::AdReview>(&data) {
                    Ok(r) => list.push(r),
                    Err(e) => log::error!("验收记录反序列化失败: {}", e),
                }
            }
            Ok(list)
        })
    }

    // ===== 成本流水账（SaaS 记账底座，只增不改） =====
    //
    // 设计约定：账本是 append-only 流水，不做 UPDATE/DELETE——对账以追加冲正实现。
    // 单位统一为"积分"（Vidu 口径 = ad_ai_credit_per_segment 配置值）；
    // LLM/TTS 等非积分消耗记 quantity、unit_cost=0，明细放 detail JSON（token 计量未接入）。

    /// 记一笔消耗流水
    pub fn insert_cost_ledger(
        &self,
        project_id: &str,
        run_id: Option<&str>,
        segment_key: Option<&str>,
        item: &str,
        quantity: i64,
        unit_cost: i64,
        detail: &serde_json::Value,
    ) -> Result<(), String> {
        let id = soma_core::utils::get_uuid();
        let data = serde_json::to_string(detail).unwrap_or_else(|_| "{}".to_string());
        self.with_conn(|conn| {
            conn.execute(
                "INSERT INTO ad_cost_ledger (id, project_id, run_id, segment_key, item, quantity, unit_cost, total_cost, detail, created_at)
                 VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10)",
                rusqlite::params![
                    id,
                    project_id,
                    run_id,
                    segment_key,
                    item,
                    quantity,
                    unit_cost,
                    quantity * unit_cost,
                    data,
                    now_iso()
                ],
            )
            .map_err(|e| e.to_string())?;
            Ok(())
        })
    }

    /// 工作单累计消耗（积分口径；unit_cost=0 的条目不计入总额但保留在流水里）
    pub fn sum_cost_ledger(&self, project_id: &str) -> Result<i64, String> {
        self.with_conn(|conn| {
            conn.query_row(
                "SELECT COALESCE(SUM(total_cost), 0) FROM ad_cost_ledger WHERE project_id = ?1",
                rusqlite::params![project_id],
                |row| row.get(0),
            )
            .map_err(|e| e.to_string())
        })
    }

    /// 成本流水按 item 汇总（前端账单明细用）
    pub fn cost_ledger_breakdown(
        &self,
        project_id: &str,
    ) -> Result<Vec<(String, i64, i64)>, String> {
        self.with_conn(|conn| {
            let mut stmt = conn
                .prepare(
                    "SELECT item, COALESCE(SUM(quantity),0), COALESCE(SUM(total_cost),0)
                     FROM ad_cost_ledger WHERE project_id = ?1 GROUP BY item ORDER BY item",
                )
                .map_err(|e| e.to_string())?;
            let rows = stmt
                .query_map(rusqlite::params![project_id], |row| {
                    Ok((
                        row.get::<_, String>(0)?,
                        row.get::<_, i64>(1)?,
                        row.get::<_, i64>(2)?,
                    ))
                })
                .map_err(|e| e.to_string())?;
            Ok(rows.flatten().collect())
        })
    }

    // ===== 发布记录（v5.5 投放回流） =====

    /// 插入发布记录（状态变更如下架应追加新行，不原地改 status）
    pub fn insert_publish(&self, p: &AdPublish) -> Result<(), String> {
        let data = serde_json::to_string(p).map_err(|e| e.to_string())?;
        self.with_conn(|conn| {
            conn.execute(
                "INSERT INTO ad_publishes (id, project_id, run_id, channel, status, data, created_at, updated_at)
                 VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8)",
                rusqlite::params![p.id, p.project_id, p.run_id, p.channel, p.status, data, p.created_at, p.updated_at],
            )
            .map_err(|e| e.to_string())?;
            Ok(())
        })
    }

    /// 工作单的发布记录（新 → 旧）
    pub fn list_publishes(&self, project_id: &str) -> Result<Vec<AdPublish>, String> {
        self.with_conn(|conn| {
            let mut stmt = conn
                .prepare(
                    "SELECT data FROM ad_publishes WHERE project_id = ?1 ORDER BY created_at DESC",
                )
                .map_err(|e| e.to_string())?;
            let rows = stmt
                .query_map(rusqlite::params![project_id], |row| row.get::<_, String>(0))
                .map_err(|e| e.to_string())?;
            let mut list = Vec::new();
            for data in rows.flatten() {
                match serde_json::from_str::<AdPublish>(&data) {
                    Ok(p) => list.push(p),
                    Err(e) => log::error!("发布记录反序列化失败: {}", e),
                }
            }
            Ok(list)
        })
    }

    /// 更新发布记录（仅用于回流指标/备注的回填；状态变更请走 insert）
    pub fn update_publish(&self, p: &AdPublish) -> Result<(), String> {
        let data = serde_json::to_string(p).map_err(|e| e.to_string())?;
        self.with_conn(|conn| {
            conn.execute(
                "UPDATE ad_publishes SET run_id=?2, channel=?3, status=?4, data=?5, updated_at=?6 WHERE id=?1",
                rusqlite::params![p.id, p.run_id, p.channel, p.status, data, p.updated_at],
            )
            .map_err(|e| e.to_string())?;
            Ok(())
        })
    }

    pub fn get_publish(&self, id: &str) -> Result<Option<AdPublish>, String> {
        self.with_conn(|conn| {
            let data: Option<String> = conn
                .query_row(
                    "SELECT data FROM ad_publishes WHERE id = ?1",
                    rusqlite::params![id],
                    |row| row.get(0),
                )
                .ok();
            data.map(|s| serde_json::from_str::<AdPublish>(&s).map_err(|e| e.to_string()))
                .transpose()
        })
    }
}

/// 模板对应的行业包（P1.5）：按行业映射到内置包；没有匹配返回 None
pub fn pack_for_template(template: &ScriptTemplate) -> Result<Option<IndustryPack>, String> {
    match soma_core::workorder::pack_id_for_template(template) {
        Some(pid) => with_ad_store(|s| s.get_industry_pack(&pid)),
        None => Ok(None),
    }
}

/// 取工作单生效模板（2026-12-29 用户拍板：活跃单跟随模板，已验收单冻结快照）
///
/// - accepted（双签验收通过，终态）：用建单快照留痕，成片可追溯
/// - 其他状态（含 done——done 仍允许重新编辑分镜）：实时读模板表，模板升级即刻生效，
///   改模板不用再手工迁库；模板被删时回落快照兜底
/// 是否冻结在建单快照：仅已验收（accepted 终态 / accepted_at 有值）冻结
///
/// done 不冻结——done 仍允许重新编辑分镜（2026-12-29 已放行 done 态重新生成/上传），
/// 若在 done 就冻结，重新编辑时会拿到旧版提示词，与「活跃单跟随模板」矛盾。
pub fn template_snapshot_frozen(project: &AdProject) -> bool {
    project.accepted_at.is_some() || project.status == STATUS_ACCEPTED
}

/// 旧模板 id → 新模板 id 的别名映射
/// 重命名后已有项目的 template_id 仍指向旧 id，通过这里自动转成新 id 查询
/// 新增重命名时在 match 里加一条即可
fn resolve_template_alias(id: &str) -> &str {
    match id {
        "t8_store_visit" => "t8_beauty_visit",
        _ => id,
    }
}

pub fn effective_template(project: &AdProject) -> Result<ScriptTemplate, String> {
    let frozen = template_snapshot_frozen(project);
    if frozen {
        if let Some(snap) = &project.template_snapshot {
            return Ok(snap.clone());
        }
    }
    if let Some(t) = with_ad_store(|s| s.get_template(&project.template_id))? {
        return Ok(t);
    }
    if let Some(snap) = &project.template_snapshot {
        return Ok(snap.clone());
    }
    Err(format!("模板 {} 不存在", project.template_id))
}

/// 拿到全局存储；未初始化时返回错误（handler 层转成用户可读文案）
pub fn with_ad_store<T>(f: impl FnOnce(&AdStore) -> Result<T, String>) -> Result<T, String> {
    let guard = lock_store();
    match guard.as_ref() {
        Some(store) => f(store),
        None => Err("广告工作单存储未初始化，请重启服务".to_string()),
    }
}

/// 依据素材与事实字段重算工作单状态并落库（上传/删除素材、更新事实后调用）
///
/// v3 §1.7：collecting → ready 迁移时触发运营通知（失败只落日志，不阻塞状态迁移）
pub fn recompute_and_save_project_status(project_id: &str) -> Result<AdProject, String> {
    let project = with_ad_store(|s| s.get_project(project_id))?
        .ok_or_else(|| format!("工作单 {} 不存在", project_id))?;
    let template = effective_template(&project)?;
    let materials = with_ad_store(|s| s.list_materials(project_id))?;
    let (is_ready, _) = soma_core::workorder::check_readiness(&template, &project, &materials);
    let mut p = project;
    let old_status = p.status.clone();
    p.status = soma_core::workorder::recompute_status(&p.status, is_ready);
    with_ad_store(|s| s.update_project(&p))?;
    if p.status == STATUS_READY && old_status != STATUS_READY {
        crate::service::notify_hook::fire_adwork_event(
            "素材齐了，待分镜".to_string(),
            format!("「{}」素材齐备，进入分镜台确认", p.name),
            None,
        );
    }
    Ok(p)
}

/// 统计某工作单槽位覆盖情况（给前端进度条用）
pub fn slot_coverage(project_id: &str) -> Result<(usize, usize), String> {
    let project = with_ad_store(|s| s.get_project(project_id))?
        .ok_or_else(|| format!("工作单 {} 不存在", project_id))?;
    let template = effective_template(&project)?;
    let materials = with_ad_store(|s| s.list_materials(project_id))?;
    let total: usize = template
        .segments
        .iter()
        .map(|seg| seg.material_slots.len())
        .sum();
    let mut done = 0usize;
    for seg in &template.segments {
        for slot in &seg.material_slots {
            if materials.iter().any(|m| {
                m.segment_key == seg.key
                    && m.slot_code == slot.code
                    && m.validation.status != VALIDATION_REJECT
            }) {
                done += 1;
            }
        }
    }
    Ok((done, total))
}

/// 状态是否为 ready（给前端徽标）
pub fn project_status_label(status: &str) -> &'static str {
    match status {
        "draft" => "新建",
        "collecting" => "采集中",
        STATUS_READY => "素材齐备",
        "storyboarding" => "分镜确认中",
        "rendering" => "合成中",
        "done" => "已完成",
        "accepted" => "已验收",
        "failed" => "失败",
        _ => "未知",
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// 2026-12-29：活跃单跟随模板规则——仅已验收冻结快照；done 未验收仍跟随（可重新编辑）
    #[test]
    fn test_template_snapshot_frozen_rule() {
        let mk = |status: &str, accepted_at: Option<&str>| -> AdProject {
            serde_json::from_value(serde_json::json!({
                "id": "p1",
                "template_id": "t7_store_traffic",
                "name": "x",
                "status": status,
                "created_at": "",
                "updated_at": "",
                "accepted_at": accepted_at
            }))
            .unwrap()
        };
        assert!(!template_snapshot_frozen(&mk("collecting", None)));
        assert!(!template_snapshot_frozen(&mk("storyboarding", None)));
        assert!(!template_snapshot_frozen(&mk("done", None)));
        assert!(template_snapshot_frozen(&mk("accepted", None)));
        assert!(template_snapshot_frozen(&mk("done", Some("2026-12-29T00:00:00Z"))));
    }

    /// 2026-12-29：台词库播种幂等 + 默认套互斥 + 增删改
    #[test]
    fn test_copy_presets_seed_and_crud() {
        let path = std::env::temp_dir().join(format!(
            "soma_ad_store_test_{}.db",
            soma_core::utils::get_uuid()
        ));
        let store = AdStore::new(path.to_str().unwrap()).unwrap();
        // 首次播种：5 套，唯一默认
        store.seed_builtin_copy_presets().unwrap();
        let list = store.list_copy_presets("t7_store_traffic").unwrap();
        assert_eq!(list.len(), 5);
        assert_eq!(list.iter().filter(|p| p.is_default).count(), 1);
        // 重复播种幂等：不重复、不覆盖用户改动
        store.seed_builtin_copy_presets().unwrap();
        assert_eq!(store.list_copy_presets("t7_store_traffic").unwrap().len(), 5);
        // 2026-12-31 P1：T8 保留 3 套（细节/好奇/场景，均章节承接）；T9 3 套
        assert_eq!(store.list_copy_presets("t8_beauty_visit").unwrap().len(), 3);
        // v3 默认套生效且唯一默认
        let t8_presets = store.list_copy_presets("t8_beauty_visit").unwrap();
        assert_eq!(t8_presets.iter().filter(|p| p.is_default).count(), 1);
        assert_eq!(store.list_copy_presets("t9_product_intro").unwrap().len(), 3);

        // 新增一套并设为默认 → 旧默认被互斥清除
        let mut p = list[1].clone();
        p.id = "test_new_preset".to_string();
        p.name = "测试新套".to_string();
        p.is_default = true;
        p.sort_order = 0;
        store.save_copy_preset(&p).unwrap();
        let list2 = store.list_copy_presets("t7_store_traffic").unwrap();
        assert_eq!(list2.len(), 6);
        assert_eq!(list2.iter().filter(|x| x.is_default).count(), 1);
        assert_eq!(list2.iter().find(|x| x.is_default).unwrap().id, "test_new_preset");
        assert_eq!(list2[0].id, "test_new_preset", "sort_order 0 应排最前");

        // 删除
        assert!(store.delete_copy_preset("test_new_preset").unwrap());
        assert_eq!(store.list_copy_presets("t7_store_traffic").unwrap().len(), 5);

        let _ = std::fs::remove_file(&path);
    }

    /// 2026-12-29 内容类型扩展第一批：T8/T9 模板首启播种 + 幂等
    #[test]
    fn test_t8_t9_templates_seeded() {
        let path = std::env::temp_dir().join(format!(
            "soma_ad_store_test_{}.db",
            soma_core::utils::get_uuid()
        ));
        let store = AdStore::new(path.to_str().unwrap()).unwrap();
        store.seed_builtin_templates().unwrap();
        let t8 = store.get_template("t8_beauty_visit").unwrap().expect("T8 未播种");
        let t9 = store.get_template("t9_product_intro").unwrap().expect("T9 未播种");
        assert_eq!(t8.segments.len(), 6);
        assert_eq!(t9.segments.len(), 4);
        // 幂等：再播不报错、版本不变（v3.0.0 分镜编排层）
        store.seed_builtin_templates().unwrap();
        assert_eq!(
            store.get_template("t8_beauty_visit").unwrap().unwrap().version,
            "3.2.0"
        );
        let _ = std::fs::remove_file(&path);
    }

    /// 升级链（2026-12-31）：库里是未改动的内置旧版（2.2.8，段无 continuity_out）→
    /// 重启播种随代码升级到 3.0.0 并带上章节/视觉基线/衔接字段；2.3.0 也在升级链内
    #[test]
    fn test_t8_upgrade_chain_2_2_8_to_3_0_0() {
        let path = std::env::temp_dir().join(format!(
            "soma_ad_store_test_{}.db",
            soma_core::utils::get_uuid()
        ));
        let store = AdStore::new(path.to_str().unwrap()).unwrap();
        // 模拟上次启动播种后的库状态：v2.2.8、①~⑤无 continuity_out
        let mut old = soma_core::workorder::t8_beauty_visit_seed();
        old.version = "2.2.8".to_string();
        for seg in &mut old.segments {
            seg.continuity_out = None;
        }
        store.seed_template(&old, None).unwrap();
        // 本次启动播种：2.2.8 在 upgrade_from 列表 → 升级为当前种子
        store.seed_builtin_templates().unwrap();
        let t8 = store
            .get_template("t8_beauty_visit")
            .unwrap()
            .expect("T8 应存在");
        assert_eq!(t8.version, "3.2.0");
        assert!(
            t8.segments[0].continuity_out.is_some(),
            "升级后①段应带 continuity_out"
        );
        let _ = std::fs::remove_file(&path);
    }
}
