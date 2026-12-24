//! 广告生产工作单存储（SQLite 持久化）
//!
//! 三张表，均沿用 tasks.db 的 JSON blob 模式：
//! - ad_templates  剧本结构模板（含内置 T1 seed）
//! - ad_projects   采集工作单实例
//! - ad_materials  上传素材记录
use lazy_static::lazy_static;
use soma_core::workorder::{AdProject, ProjectMaterial, ScriptTemplate, STATUS_READY, VALIDATION_REJECT};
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
            CREATE INDEX IF NOT EXISTS idx_ad_materials_project ON ad_materials(project_id);",
        )
        .map_err(|e| format!("SQLite 建表失败: {}", e))?;
        Ok(Self {
            conn: Mutex::new(conn),
        })
    }

    /// 播种内置模板（已存在同 id 模板则跳过，不覆盖用户改动）
    fn seed_builtin_templates(&self) -> Result<(), String> {
        let t1 = soma_core::workorder::t1_product_ad_seed();
        let conn = self.conn.lock().unwrap_or_else(|e| e.into_inner());
        let exists: bool = conn
            .query_row(
                "SELECT COUNT(*) FROM ad_templates WHERE id = ?1",
                rusqlite::params![t1.id],
                |row| row.get::<_, i64>(0),
            )
            .map(|n| n > 0)
            .map_err(|e| e.to_string())?;
        if exists {
            return Ok(());
        }
        let data = serde_json::to_string(&t1).map_err(|e| e.to_string())?;
        conn.execute(
            "INSERT INTO ad_templates (id, data, updated_at) VALUES (?1, ?2, ?3)",
            rusqlite::params![t1.id, data, now_iso()],
        )
        .map_err(|e| e.to_string())?;
        log::info!("内置模板 {} 已播种", t1.id);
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
        self.with_conn(|conn| {
            let data: Option<String> = conn
                .query_row(
                    "SELECT data FROM ad_templates WHERE id = ?1",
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
            conn.execute("DELETE FROM ad_materials WHERE project_id = ?1", rusqlite::params![id])
                .map_err(|e| e.to_string())?;
            let n = conn
                .execute("DELETE FROM ad_projects WHERE id = ?1", rusqlite::params![id])
                .map_err(|e| e.to_string())?;
            Ok(n > 0)
        })
    }

    // ===== 素材 =====

    pub fn insert_material(&self, mut material: ProjectMaterial) -> Result<ProjectMaterial, String> {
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
                conn.execute("DELETE FROM ad_materials WHERE id = ?1", rusqlite::params![id])
                    .map_err(|e| e.to_string())?;
                Ok(())
            })?;
        }
        Ok(material)
    }
}

/// 拿到全局存储；未初始化时返回错误（handler 层转成用户可读文案）
pub fn with_ad_store<T>(f: impl FnOnce(&AdStore) -> Result<T, String>) -> Result<T, String> {
    let guard = lock_store();
    match guard.as_ref() {
        Some(store) => f(store),
        None => Err("广告工作单存储未初始化，请重启服务".to_string()),
    }
}

/// 依据素材与事实字段重算项目状态并落库（上传/删除素材、更新事实后调用）
pub fn recompute_and_save_project_status(project_id: &str) -> Result<AdProject, String> {
    let project = with_ad_store(|s| s.get_project(project_id))?
        .ok_or_else(|| format!("工作单 {} 不存在", project_id))?;
    let template = with_ad_store(|s| s.get_template(&project.template_id))?
        .ok_or_else(|| format!("模板 {} 不存在", project.template_id))?;
    let materials = with_ad_store(|s| s.list_materials(project_id))?;
    let (is_ready, _) =
        soma_core::workorder::check_readiness(&template, &project, &materials);
    let mut p = project;
    p.status = soma_core::workorder::recompute_status(&p.status, is_ready);
    with_ad_store(|s| s.update_project(&p))?;
    Ok(p)
}

/// 统计某工作单槽位覆盖情况（给前端进度条用）
pub fn slot_coverage(project_id: &str) -> Result<(usize, usize), String> {
    let project = with_ad_store(|s| s.get_project(project_id))?
        .ok_or_else(|| format!("工作单 {} 不存在", project_id))?;
    let template = with_ad_store(|s| s.get_template(&project.template_id))?
        .ok_or_else(|| format!("模板 {} 不存在", project.template_id))?;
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
        "failed" => "失败",
        _ => "未知",
    }
}
