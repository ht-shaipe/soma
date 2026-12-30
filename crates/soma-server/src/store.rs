/// 任务存储抽象模块
///
/// 提供 TaskStore trait，支持内存、Redis 和 SQLite 三种后端实现。
/// SQLite 后端为默认实现，任务数据持久化到本地数据库文件。
/// Redis 后端需启用 `redis` feature。
use soma_core::models::{DigitalHumanTaskInfo, ImageStoryTaskInfo, TaskInfo, VideoMixTaskInfo};
use std::collections::HashMap;
use std::sync::Mutex;

/// 任务存储 trait
///
/// 同时支持视频任务（TaskInfo）和数字人任务（DigitalHumanTaskInfo）两类任务，
/// 通过独立的方法集区分，不破坏存量 TaskInfo 接口。
pub trait TaskStore: Send + Sync {
    fn create(&self, task: TaskInfo);
    fn get(&self, task_id: &str) -> Option<TaskInfo>;
    fn get_all(&self) -> Vec<TaskInfo>;
    fn update(&self, task_id: &str, f: Box<dyn FnOnce(&mut TaskInfo) + Send + 'static>);
    fn delete(&self, task_id: &str) -> bool;

    /// 数字人任务：创建
    fn create_dh(&self, task: DigitalHumanTaskInfo);
    /// 数字人任务：查询单个
    fn get_dh(&self, task_id: &str) -> Option<DigitalHumanTaskInfo>;
    /// 数字人任务：查询全部
    fn get_all_dh(&self) -> Vec<DigitalHumanTaskInfo>;
    /// 数字人任务：更新
    fn update_dh(
        &self,
        task_id: &str,
        f: Box<dyn FnOnce(&mut DigitalHumanTaskInfo) + Send + 'static>,
    );
    /// 数字人任务：删除
    fn delete_dh(&self, task_id: &str) -> bool;

    /// 图片故事任务：创建
    fn create_image_story(&self, task: ImageStoryTaskInfo);
    /// 图片故事任务：查询单个
    fn get_image_story(&self, task_id: &str) -> Option<ImageStoryTaskInfo>;
    /// 图片故事任务：查询全部
    fn get_all_image_story(&self) -> Vec<ImageStoryTaskInfo>;
    /// 图片故事任务：更新
    fn update_image_story(
        &self,
        task_id: &str,
        f: Box<dyn FnOnce(&mut ImageStoryTaskInfo) + Send + 'static>,
    );
    /// 图片故事任务：删除
    fn delete_image_story(&self, task_id: &str) -> bool;

    /// 视频混剪任务：创建
    fn create_video_mix(&self, task: VideoMixTaskInfo);
    /// 视频混剪任务：查询单个
    fn get_video_mix(&self, task_id: &str) -> Option<VideoMixTaskInfo>;
    /// 视频混剪任务：查询全部
    fn get_all_video_mix(&self) -> Vec<VideoMixTaskInfo>;
    /// 视频混剪任务：更新
    fn update_video_mix(
        &self,
        task_id: &str,
        f: Box<dyn FnOnce(&mut VideoMixTaskInfo) + Send + 'static>,
    );
    /// 视频混剪任务：删除
    fn delete_video_mix(&self, task_id: &str) -> bool;
}

/// 内存任务存储
pub struct InMemoryTaskStore {
    store: Mutex<HashMap<String, TaskInfo>>,
    /// 数字人任务存储
    dh_store: Mutex<HashMap<String, DigitalHumanTaskInfo>>,
    /// 图片故事任务存储
    image_story_store: Mutex<HashMap<String, ImageStoryTaskInfo>>,
    /// 视频混剪任务存储
    video_mix_store: Mutex<HashMap<String, VideoMixTaskInfo>>,
}

impl Default for InMemoryTaskStore {
    fn default() -> Self {
        Self::new()
    }
}

impl InMemoryTaskStore {
    /// 创建内存任务存储（进程内缓存，供测试或无持久化场景）
    pub fn new() -> Self {
        Self {
            store: Mutex::new(HashMap::new()),
            dh_store: Mutex::new(HashMap::new()),
            image_story_store: Mutex::new(HashMap::new()),
            video_mix_store: Mutex::new(HashMap::new()),
        }
    }
}

impl TaskStore for InMemoryTaskStore {
    fn create(&self, task: TaskInfo) {
        let mut store = self.store.lock().unwrap_or_else(|e| {
            log::error!("InMemoryTaskStore Mutex 中毒，强制恢复: {}", e);
            e.into_inner()
        });
        store.insert(task.task_id.clone(), task);
    }

    fn get(&self, task_id: &str) -> Option<TaskInfo> {
        let store = self.store.lock().unwrap_or_else(|e| {
            log::error!("InMemoryTaskStore Mutex 中毒，强制恢复: {}", e);
            e.into_inner()
        });
        store.get(task_id).cloned()
    }

    fn get_all(&self) -> Vec<TaskInfo> {
        let store = self.store.lock().unwrap_or_else(|e| {
            log::error!("InMemoryTaskStore Mutex 中毒，强制恢复: {}", e);
            e.into_inner()
        });
        store.values().cloned().collect()
    }

    fn update(&self, task_id: &str, f: Box<dyn FnOnce(&mut TaskInfo) + Send>) {
        let mut store = self.store.lock().unwrap_or_else(|e| {
            log::error!("InMemoryTaskStore Mutex 中毒，强制恢复: {}", e);
            e.into_inner()
        });
        if let Some(task) = store.get_mut(task_id) {
            f(task);
        }
    }

    fn delete(&self, task_id: &str) -> bool {
        let mut store = self.store.lock().unwrap_or_else(|e| {
            log::error!("InMemoryTaskStore Mutex 中毒，强制恢复: {}", e);
            e.into_inner()
        });
        store.remove(task_id).is_some()
    }

    fn create_dh(&self, task: DigitalHumanTaskInfo) {
        let mut store = self.dh_store.lock().unwrap_or_else(|e| {
            log::error!("InMemoryTaskStore dh_store Mutex 中毒，强制恢复: {}", e);
            e.into_inner()
        });
        store.insert(task.task_id.clone(), task);
    }

    fn get_dh(&self, task_id: &str) -> Option<DigitalHumanTaskInfo> {
        let store = self.dh_store.lock().unwrap_or_else(|e| {
            log::error!("InMemoryTaskStore dh_store Mutex 中毒，强制恢复: {}", e);
            e.into_inner()
        });
        store.get(task_id).cloned()
    }

    fn get_all_dh(&self) -> Vec<DigitalHumanTaskInfo> {
        let store = self.dh_store.lock().unwrap_or_else(|e| {
            log::error!("InMemoryTaskStore dh_store Mutex 中毒，强制恢复: {}", e);
            e.into_inner()
        });
        store.values().cloned().collect()
    }

    fn update_dh(&self, task_id: &str, f: Box<dyn FnOnce(&mut DigitalHumanTaskInfo) + Send>) {
        let mut store = self.dh_store.lock().unwrap_or_else(|e| {
            log::error!("InMemoryTaskStore dh_store Mutex 中毒，强制恢复: {}", e);
            e.into_inner()
        });
        if let Some(task) = store.get_mut(task_id) {
            f(task);
        }
    }

    fn delete_dh(&self, task_id: &str) -> bool {
        let mut store = self.dh_store.lock().unwrap_or_else(|e| {
            log::error!("InMemoryTaskStore dh_store Mutex 中毒，强制恢复: {}", e);
            e.into_inner()
        });
        store.remove(task_id).is_some()
    }

    fn create_image_story(&self, task: ImageStoryTaskInfo) {
        let mut store = self.image_story_store.lock().unwrap_or_else(|e| {
            log::error!(
                "InMemoryTaskStore image_story_store Mutex 中毒，强制恢复: {}",
                e
            );
            e.into_inner()
        });
        store.insert(task.task_id.clone(), task);
    }

    fn get_image_story(&self, task_id: &str) -> Option<ImageStoryTaskInfo> {
        let store = self.image_story_store.lock().unwrap_or_else(|e| {
            log::error!(
                "InMemoryTaskStore image_story_store Mutex 中毒，强制恢复: {}",
                e
            );
            e.into_inner()
        });
        store.get(task_id).cloned()
    }

    fn get_all_image_story(&self) -> Vec<ImageStoryTaskInfo> {
        let store = self.image_story_store.lock().unwrap_or_else(|e| {
            log::error!(
                "InMemoryTaskStore image_story_store Mutex 中毒，强制恢复: {}",
                e
            );
            e.into_inner()
        });
        store.values().cloned().collect()
    }

    fn update_image_story(
        &self,
        task_id: &str,
        f: Box<dyn FnOnce(&mut ImageStoryTaskInfo) + Send>,
    ) {
        let mut store = self.image_story_store.lock().unwrap_or_else(|e| {
            log::error!(
                "InMemoryTaskStore image_story_store Mutex 中毒，强制恢复: {}",
                e
            );
            e.into_inner()
        });
        if let Some(task) = store.get_mut(task_id) {
            f(task);
        }
    }

    fn delete_image_story(&self, task_id: &str) -> bool {
        let mut store = self.image_story_store.lock().unwrap_or_else(|e| {
            log::error!(
                "InMemoryTaskStore image_story_store Mutex 中毒，强制恢复: {}",
                e
            );
            e.into_inner()
        });
        store.remove(task_id).is_some()
    }

    fn create_video_mix(&self, task: VideoMixTaskInfo) {
        let mut store = self.video_mix_store.lock().unwrap_or_else(|e| {
            log::error!(
                "InMemoryTaskStore video_mix_store Mutex 中毒，强制恢复: {}",
                e
            );
            e.into_inner()
        });
        store.insert(task.task_id.clone(), task);
    }

    fn get_video_mix(&self, task_id: &str) -> Option<VideoMixTaskInfo> {
        let store = self.video_mix_store.lock().unwrap_or_else(|e| {
            log::error!(
                "InMemoryTaskStore video_mix_store Mutex 中毒，强制恢复: {}",
                e
            );
            e.into_inner()
        });
        store.get(task_id).cloned()
    }

    fn get_all_video_mix(&self) -> Vec<VideoMixTaskInfo> {
        let store = self.video_mix_store.lock().unwrap_or_else(|e| {
            log::error!(
                "InMemoryTaskStore video_mix_store Mutex 中毒，强制恢复: {}",
                e
            );
            e.into_inner()
        });
        store.values().cloned().collect()
    }

    fn update_video_mix(&self, task_id: &str, f: Box<dyn FnOnce(&mut VideoMixTaskInfo) + Send>) {
        let mut store = self.video_mix_store.lock().unwrap_or_else(|e| {
            log::error!(
                "InMemoryTaskStore video_mix_store Mutex 中毒，强制恢复: {}",
                e
            );
            e.into_inner()
        });
        if let Some(task) = store.get_mut(task_id) {
            f(task);
        }
    }

    fn delete_video_mix(&self, task_id: &str) -> bool {
        let mut store = self.video_mix_store.lock().unwrap_or_else(|e| {
            log::error!(
                "InMemoryTaskStore video_mix_store Mutex 中毒，强制恢复: {}",
                e
            );
            e.into_inner()
        });
        store.remove(task_id).is_some()
    }
}

/// SQLite 任务存储（持久化）
pub struct SqliteTaskStore {
    conn: Mutex<rusqlite::Connection>,
}

impl SqliteTaskStore {
    /// 打开或创建 SQLite 任务存储（WAL 模式）
    pub fn new(db_path: &str) -> Result<Self, String> {
        let conn = rusqlite::Connection::open(db_path)
            .map_err(|e| format!("SQLite 打开失败 {}: {}", db_path, e))?;
        conn.execute_batch("PRAGMA journal_mode=WAL; PRAGMA synchronous=NORMAL;")
            .map_err(|e| format!("SQLite PRAGMA 设置失败: {}", e))?;
        conn.execute(
            "CREATE TABLE IF NOT EXISTS tasks (
                task_id TEXT PRIMARY KEY,
                data TEXT NOT NULL,
                state INTEGER NOT NULL,
                progress INTEGER NOT NULL DEFAULT 0,
                created_at TEXT NOT NULL,
                updated_at TEXT NOT NULL
            )",
            [],
        )
        .map_err(|e| format!("SQLite 建表失败: {}", e))?;
        conn.execute(
            "CREATE INDEX IF NOT EXISTS idx_tasks_state ON tasks(state)",
            [],
        )
        .map_err(|e| format!("SQLite 建索引失败: {}", e))?;
        conn.execute(
            "CREATE INDEX IF NOT EXISTS idx_tasks_updated_at ON tasks(updated_at)",
            [],
        )
        .map_err(|e| format!("SQLite 建索引失败: {}", e))?;
        conn.execute(
            "CREATE TABLE IF NOT EXISTS dh_tasks (
                task_id TEXT PRIMARY KEY,
                data TEXT NOT NULL,
                state INTEGER NOT NULL,
                progress INTEGER NOT NULL DEFAULT 0,
                created_at TEXT NOT NULL,
                updated_at TEXT NOT NULL
            )",
            [],
        )
        .map_err(|e| format!("SQLite 建 dh_tasks 表失败: {}", e))?;
        conn.execute(
            "CREATE INDEX IF NOT EXISTS idx_dh_tasks_state ON dh_tasks(state)",
            [],
        )
        .map_err(|e| format!("SQLite 建 dh_tasks 索引失败: {}", e))?;
        conn.execute(
            "CREATE INDEX IF NOT EXISTS idx_dh_tasks_updated_at ON dh_tasks(updated_at)",
            [],
        )
        .map_err(|e| format!("SQLite 建 dh_tasks 索引失败: {}", e))?;
        conn.execute(
            "CREATE TABLE IF NOT EXISTS image_story_tasks (
                task_id TEXT PRIMARY KEY,
                data TEXT NOT NULL,
                state INTEGER NOT NULL,
                progress INTEGER NOT NULL DEFAULT 0,
                created_at TEXT NOT NULL,
                updated_at TEXT NOT NULL
            )",
            [],
        )
        .map_err(|e| format!("SQLite 建 image_story_tasks 表失败: {}", e))?;
        conn.execute(
            "CREATE INDEX IF NOT EXISTS idx_image_story_tasks_state ON image_story_tasks(state)",
            [],
        )
        .map_err(|e| format!("SQLite 建 image_story_tasks 索引失败: {}", e))?;
        conn.execute(
            "CREATE INDEX IF NOT EXISTS idx_image_story_tasks_updated_at ON image_story_tasks(updated_at)",
            [],
        ).map_err(|e| format!("SQLite 建 image_story_tasks 索引失败: {}", e))?;
        conn.execute(
            "CREATE TABLE IF NOT EXISTS video_mix_tasks (
                task_id TEXT PRIMARY KEY,
                data TEXT NOT NULL,
                state INTEGER NOT NULL,
                progress INTEGER NOT NULL DEFAULT 0,
                created_at TEXT NOT NULL,
                updated_at TEXT NOT NULL
            )",
            [],
        )
        .map_err(|e| format!("SQLite 建 video_mix_tasks 表失败: {}", e))?;
        conn.execute(
            "CREATE INDEX IF NOT EXISTS idx_video_mix_tasks_state ON video_mix_tasks(state)",
            [],
        )
        .map_err(|e| format!("SQLite 建 video_mix_tasks 索引失败: {}", e))?;
        conn.execute(
            "CREATE INDEX IF NOT EXISTS idx_video_mix_tasks_updated_at ON video_mix_tasks(updated_at)",
            [],
        )
        .map_err(|e| format!("SQLite 建 video_mix_tasks 索引失败: {}", e))?;
        Ok(Self {
            conn: Mutex::new(conn),
        })
    }

    fn task_to_row(task: &TaskInfo) -> (String, i32, u32, String, String) {
        let data = serde_json::to_string(task).unwrap_or_else(|e| {
            log::error!("任务序列化失败 {}: {}", task.task_id, e);
            "{}".to_string()
        });
        let created_at = task.created_at.to_rfc3339();
        let updated_at = task.updated_at.to_rfc3339();
        (data, task.state, task.progress, created_at, updated_at)
    }

    fn row_to_task(data: &str) -> Option<TaskInfo> {
        serde_json::from_str(data)
            .map_err(|e| {
                log::error!("任务反序列化失败: {}", e);
                e
            })
            .ok()
    }

    fn dh_task_to_row(task: &DigitalHumanTaskInfo) -> (String, i32, u32, String, String) {
        let data = serde_json::to_string(task).unwrap_or_else(|e| {
            log::error!("数字人任务序列化失败 {}: {}", task.task_id, e);
            "{}".to_string()
        });
        let created_at = task.created_at.to_rfc3339();
        let updated_at = task.updated_at.to_rfc3339();
        (data, task.state, task.progress, created_at, updated_at)
    }

    fn row_to_dh_task(data: &str) -> Option<DigitalHumanTaskInfo> {
        serde_json::from_str(data)
            .map_err(|e| {
                log::error!("数字人任务反序列化失败: {}", e);
                e
            })
            .ok()
    }

    fn image_story_task_to_row(task: &ImageStoryTaskInfo) -> (String, i32, u32, String, String) {
        let data = serde_json::to_string(task).unwrap_or_else(|e| {
            log::error!("图片故事任务序列化失败 {}: {}", task.task_id, e);
            "{}".to_string()
        });
        let created_at = task.created_at.to_rfc3339();
        let updated_at = task.updated_at.to_rfc3339();
        (data, task.state, task.progress, created_at, updated_at)
    }

    fn row_to_image_story_task(data: &str) -> Option<ImageStoryTaskInfo> {
        serde_json::from_str(data)
            .map_err(|e| {
                log::error!("图片故事任务反序列化失败: {}", e);
                e
            })
            .ok()
    }

    fn video_mix_task_to_row(task: &VideoMixTaskInfo) -> (String, i32, u32, String, String) {
        let data = serde_json::to_string(task).unwrap_or_else(|e| {
            log::error!("混剪任务序列化失败 {}: {}", task.task_id, e);
            "{}".to_string()
        });
        let created_at = task.created_at.to_rfc3339();
        let updated_at = task.updated_at.to_rfc3339();
        (data, task.state, task.progress, created_at, updated_at)
    }

    fn row_to_video_mix_task(data: &str) -> Option<VideoMixTaskInfo> {
        serde_json::from_str(data)
            .map_err(|e| {
                log::error!("混剪任务反序列化失败: {}", e);
                e
            })
            .ok()
    }
}

impl TaskStore for SqliteTaskStore {
    fn create(&self, task: TaskInfo) {
        let conn = match self.conn.lock() {
            Ok(c) => c,
            Err(e) => {
                log::error!("SqliteTaskStore Mutex 中毒: {}", e);
                return;
            }
        };
        let (data, state, progress, created_at, updated_at) = Self::task_to_row(&task);
        if let Err(e) = conn.execute(
            "INSERT OR REPLACE INTO tasks (task_id, data, state, progress, created_at, updated_at) VALUES (?1, ?2, ?3, ?4, ?5, ?6)",
            rusqlite::params![task.task_id, data, state, progress, created_at, updated_at],
        ) {
            log::error!("SQLite 创建任务失败 {}: {}", task.task_id, e);
        }
    }

    fn get(&self, task_id: &str) -> Option<TaskInfo> {
        let conn = match self.conn.lock() {
            Ok(c) => c,
            Err(e) => {
                log::error!("SqliteTaskStore Mutex 中毒: {}", e);
                return None;
            }
        };
        let mut stmt = conn
            .prepare("SELECT data FROM tasks WHERE task_id = ?1")
            .ok()?;
        let data: String = stmt
            .query_row(rusqlite::params![task_id], |row| row.get(0))
            .ok()?;
        Self::row_to_task(&data)
    }

    fn get_all(&self) -> Vec<TaskInfo> {
        let conn = match self.conn.lock() {
            Ok(c) => c,
            Err(e) => {
                log::error!("SqliteTaskStore Mutex 中毒: {}", e);
                return vec![];
            }
        };
        let mut stmt = match conn.prepare("SELECT data FROM tasks ORDER BY updated_at DESC") {
            Ok(s) => s,
            Err(e) => {
                log::error!("SQLite 查询任务失败: {}", e);
                return vec![];
            }
        };
        let rows = stmt.query_map([], |row| {
            let data: String = row.get(0)?;
            Ok(data)
        });
        let mut tasks = Vec::new();
        match rows {
            Ok(iter) => {
                for data in iter.flatten() {
                    if let Some(task) = Self::row_to_task(&data) {
                        tasks.push(task);
                    }
                }
            }
            Err(e) => log::error!("SQLite 遍历任务失败: {}", e),
        }
        tasks
    }

    fn update(&self, task_id: &str, f: Box<dyn FnOnce(&mut TaskInfo) + Send>) {
        let conn = match self.conn.lock() {
            Ok(c) => c,
            Err(e) => {
                log::error!("SqliteTaskStore Mutex 中毒: {}", e);
                return;
            }
        };
        let mut stmt = match conn.prepare("SELECT data FROM tasks WHERE task_id = ?1") {
            Ok(s) => s,
            Err(e) => {
                log::error!("SQLite 查询任务失败: {}", e);
                return;
            }
        };
        let data: String = match stmt.query_row(rusqlite::params![task_id], |row| row.get(0)) {
            Ok(d) => d,
            Err(e) => {
                log::error!("SQLite 获取任务 {} 失败: {}", task_id, e);
                return;
            }
        };
        let mut task = match Self::row_to_task(&data) {
            Some(t) => t,
            None => return,
        };
        f(&mut task);
        let (new_data, state, progress, _, updated_at) = Self::task_to_row(&task);
        if let Err(e) = conn.execute(
            "UPDATE tasks SET data = ?1, state = ?2, progress = ?3, updated_at = ?4 WHERE task_id = ?5",
            rusqlite::params![new_data, state, progress, updated_at, task_id],
        ) {
            log::error!("SQLite 更新任务 {} 失败: {}", task_id, e);
        }
    }

    fn delete(&self, task_id: &str) -> bool {
        let conn = match self.conn.lock() {
            Ok(c) => c,
            Err(e) => {
                log::error!("SqliteTaskStore Mutex 中毒: {}", e);
                return false;
            }
        };
        match conn.execute(
            "DELETE FROM tasks WHERE task_id = ?1",
            rusqlite::params![task_id],
        ) {
            Ok(n) => n > 0,
            Err(e) => {
                log::error!("SQLite 删除任务 {} 失败: {}", task_id, e);
                false
            }
        }
    }

    fn create_dh(&self, task: DigitalHumanTaskInfo) {
        let conn = match self.conn.lock() {
            Ok(c) => c,
            Err(e) => {
                log::error!("SqliteTaskStore Mutex 中毒: {}", e);
                return;
            }
        };
        let (data, state, progress, created_at, updated_at) = Self::dh_task_to_row(&task);
        if let Err(e) = conn.execute(
            "INSERT OR REPLACE INTO dh_tasks (task_id, data, state, progress, created_at, updated_at) VALUES (?1, ?2, ?3, ?4, ?5, ?6)",
            rusqlite::params![task.task_id, data, state, progress, created_at, updated_at],
        ) {
            log::error!("SQLite 创建数字人任务失败 {}: {}", task.task_id, e);
        }
    }

    fn get_dh(&self, task_id: &str) -> Option<DigitalHumanTaskInfo> {
        let conn = match self.conn.lock() {
            Ok(c) => c,
            Err(e) => {
                log::error!("SqliteTaskStore Mutex 中毒: {}", e);
                return None;
            }
        };
        let mut stmt = conn
            .prepare("SELECT data FROM dh_tasks WHERE task_id = ?1")
            .ok()?;
        let data: String = stmt
            .query_row(rusqlite::params![task_id], |row| row.get(0))
            .ok()?;
        Self::row_to_dh_task(&data)
    }

    fn get_all_dh(&self) -> Vec<DigitalHumanTaskInfo> {
        let conn = match self.conn.lock() {
            Ok(c) => c,
            Err(e) => {
                log::error!("SqliteTaskStore Mutex 中毒: {}", e);
                return vec![];
            }
        };
        let mut stmt = match conn.prepare("SELECT data FROM dh_tasks ORDER BY updated_at DESC") {
            Ok(s) => s,
            Err(e) => {
                log::error!("SQLite 查询数字人任务失败: {}", e);
                return vec![];
            }
        };
        let rows = stmt.query_map([], |row| {
            let data: String = row.get(0)?;
            Ok(data)
        });
        let mut tasks = Vec::new();
        match rows {
            Ok(iter) => {
                for data in iter.flatten() {
                    if let Some(task) = Self::row_to_dh_task(&data) {
                        tasks.push(task);
                    }
                }
            }
            Err(e) => log::error!("SQLite 遍历数字人任务失败: {}", e),
        }
        tasks
    }

    fn update_dh(&self, task_id: &str, f: Box<dyn FnOnce(&mut DigitalHumanTaskInfo) + Send>) {
        let conn = match self.conn.lock() {
            Ok(c) => c,
            Err(e) => {
                log::error!("SqliteTaskStore Mutex 中毒: {}", e);
                return;
            }
        };
        let mut stmt = match conn.prepare("SELECT data FROM dh_tasks WHERE task_id = ?1") {
            Ok(s) => s,
            Err(e) => {
                log::error!("SQLite 查询数字人任务失败: {}", e);
                return;
            }
        };
        let data: String = match stmt.query_row(rusqlite::params![task_id], |row| row.get(0)) {
            Ok(d) => d,
            Err(e) => {
                log::error!("SQLite 获取数字人任务 {} 失败: {}", task_id, e);
                return;
            }
        };
        let mut task = match Self::row_to_dh_task(&data) {
            Some(t) => t,
            None => return,
        };
        f(&mut task);
        let (new_data, state, progress, _, updated_at) = Self::dh_task_to_row(&task);
        if let Err(e) = conn.execute(
            "UPDATE dh_tasks SET data = ?1, state = ?2, progress = ?3, updated_at = ?4 WHERE task_id = ?5",
            rusqlite::params![new_data, state, progress, updated_at, task_id],
        ) {
            log::error!("SQLite 更新数字人任务 {} 失败: {}", task_id, e);
        }
    }

    fn delete_dh(&self, task_id: &str) -> bool {
        let conn = match self.conn.lock() {
            Ok(c) => c,
            Err(e) => {
                log::error!("SqliteTaskStore Mutex 中毒: {}", e);
                return false;
            }
        };
        match conn.execute(
            "DELETE FROM dh_tasks WHERE task_id = ?1",
            rusqlite::params![task_id],
        ) {
            Ok(n) => n > 0,
            Err(e) => {
                log::error!("SQLite 删除数字人任务 {} 失败: {}", task_id, e);
                false
            }
        }
    }

    fn create_image_story(&self, task: ImageStoryTaskInfo) {
        let conn = match self.conn.lock() {
            Ok(c) => c,
            Err(e) => {
                log::error!("SqliteTaskStore Mutex 中毒: {}", e);
                return;
            }
        };
        let (data, state, progress, created_at, updated_at) = Self::image_story_task_to_row(&task);
        if let Err(e) = conn.execute(
            "INSERT OR REPLACE INTO image_story_tasks (task_id, data, state, progress, created_at, updated_at) VALUES (?1, ?2, ?3, ?4, ?5, ?6)",
            rusqlite::params![task.task_id, data, state, progress, created_at, updated_at],
        ) {
            log::error!("SQLite 创建图片故事任务失败 {}: {}", task.task_id, e);
        }
    }

    fn get_image_story(&self, task_id: &str) -> Option<ImageStoryTaskInfo> {
        let conn = match self.conn.lock() {
            Ok(c) => c,
            Err(e) => {
                log::error!("SqliteTaskStore Mutex 中毒: {}", e);
                return None;
            }
        };
        let mut stmt = conn
            .prepare("SELECT data FROM image_story_tasks WHERE task_id = ?1")
            .ok()?;
        let data: String = stmt
            .query_row(rusqlite::params![task_id], |row| row.get(0))
            .ok()?;
        Self::row_to_image_story_task(&data)
    }

    fn get_all_image_story(&self) -> Vec<ImageStoryTaskInfo> {
        let conn = match self.conn.lock() {
            Ok(c) => c,
            Err(e) => {
                log::error!("SqliteTaskStore Mutex 中毒: {}", e);
                return vec![];
            }
        };
        let mut stmt =
            match conn.prepare("SELECT data FROM image_story_tasks ORDER BY updated_at DESC") {
                Ok(s) => s,
                Err(e) => {
                    log::error!("SQLite 查询图片故事任务失败: {}", e);
                    return vec![];
                }
            };
        let rows = stmt.query_map([], |row| {
            let data: String = row.get(0)?;
            Ok(data)
        });
        let mut tasks = Vec::new();
        match rows {
            Ok(iter) => {
                for data in iter.flatten() {
                    if let Some(task) = Self::row_to_image_story_task(&data) {
                        tasks.push(task);
                    }
                }
            }
            Err(e) => log::error!("SQLite 遍历图片故事任务失败: {}", e),
        }
        tasks
    }

    fn update_image_story(
        &self,
        task_id: &str,
        f: Box<dyn FnOnce(&mut ImageStoryTaskInfo) + Send>,
    ) {
        let conn = match self.conn.lock() {
            Ok(c) => c,
            Err(e) => {
                log::error!("SqliteTaskStore Mutex 中毒: {}", e);
                return;
            }
        };
        let mut stmt = match conn.prepare("SELECT data FROM image_story_tasks WHERE task_id = ?1") {
            Ok(s) => s,
            Err(e) => {
                log::error!("SQLite 查询图片故事任务失败: {}", e);
                return;
            }
        };
        let data: String = match stmt.query_row(rusqlite::params![task_id], |row| row.get(0)) {
            Ok(d) => d,
            Err(e) => {
                log::error!("SQLite 获取图片故事任务 {} 失败: {}", task_id, e);
                return;
            }
        };
        let mut task = match Self::row_to_image_story_task(&data) {
            Some(t) => t,
            None => return,
        };
        f(&mut task);
        let (new_data, state, progress, _, updated_at) = Self::image_story_task_to_row(&task);
        if let Err(e) = conn.execute(
            "UPDATE image_story_tasks SET data = ?1, state = ?2, progress = ?3, updated_at = ?4 WHERE task_id = ?5",
            rusqlite::params![new_data, state, progress, updated_at, task_id],
        ) {
            log::error!("SQLite 更新图片故事任务 {} 失败: {}", task_id, e);
        }
    }

    fn delete_image_story(&self, task_id: &str) -> bool {
        let conn = match self.conn.lock() {
            Ok(c) => c,
            Err(e) => {
                log::error!("SqliteTaskStore Mutex 中毒: {}", e);
                return false;
            }
        };
        match conn.execute(
            "DELETE FROM image_story_tasks WHERE task_id = ?1",
            rusqlite::params![task_id],
        ) {
            Ok(n) => n > 0,
            Err(e) => {
                log::error!("SQLite 删除图片故事任务 {} 失败: {}", task_id, e);
                false
            }
        }
    }

    fn create_video_mix(&self, task: VideoMixTaskInfo) {
        let conn = match self.conn.lock() {
            Ok(c) => c,
            Err(e) => {
                log::error!("SqliteTaskStore Mutex 中毒: {}", e);
                return;
            }
        };
        let (data, state, progress, created_at, updated_at) = Self::video_mix_task_to_row(&task);
        if let Err(e) = conn.execute(
            "INSERT OR REPLACE INTO video_mix_tasks (task_id, data, state, progress, created_at, updated_at) VALUES (?1, ?2, ?3, ?4, ?5, ?6)",
            rusqlite::params![task.task_id, data, state, progress, created_at, updated_at],
        ) {
            log::error!("SQLite 创建混剪任务失败 {}: {}", task.task_id, e);
        }
    }

    fn get_video_mix(&self, task_id: &str) -> Option<VideoMixTaskInfo> {
        let conn = match self.conn.lock() {
            Ok(c) => c,
            Err(e) => {
                log::error!("SqliteTaskStore Mutex 中毒: {}", e);
                return None;
            }
        };
        let mut stmt = conn
            .prepare("SELECT data FROM video_mix_tasks WHERE task_id = ?1")
            .ok()?;
        let data: String = stmt
            .query_row(rusqlite::params![task_id], |row| row.get(0))
            .ok()?;
        Self::row_to_video_mix_task(&data)
    }

    fn get_all_video_mix(&self) -> Vec<VideoMixTaskInfo> {
        let conn = match self.conn.lock() {
            Ok(c) => c,
            Err(e) => {
                log::error!("SqliteTaskStore Mutex 中毒: {}", e);
                return vec![];
            }
        };
        let mut stmt =
            match conn.prepare("SELECT data FROM video_mix_tasks ORDER BY updated_at DESC") {
                Ok(s) => s,
                Err(e) => {
                    log::error!("SQLite 查询混剪任务失败: {}", e);
                    return vec![];
                }
            };
        let rows = stmt.query_map([], |row| {
            let data: String = row.get(0)?;
            Ok(data)
        });
        let mut tasks = Vec::new();
        match rows {
            Ok(iter) => {
                for data in iter.flatten() {
                    if let Some(task) = Self::row_to_video_mix_task(&data) {
                        tasks.push(task);
                    }
                }
            }
            Err(e) => log::error!("SQLite 遍历混剪任务失败: {}", e),
        }
        tasks
    }

    fn update_video_mix(&self, task_id: &str, f: Box<dyn FnOnce(&mut VideoMixTaskInfo) + Send>) {
        let conn = match self.conn.lock() {
            Ok(c) => c,
            Err(e) => {
                log::error!("SqliteTaskStore Mutex 中毒: {}", e);
                return;
            }
        };
        let mut stmt = match conn.prepare("SELECT data FROM video_mix_tasks WHERE task_id = ?1") {
            Ok(s) => s,
            Err(e) => {
                log::error!("SQLite 查询混剪任务失败: {}", e);
                return;
            }
        };
        let data: String = match stmt.query_row(rusqlite::params![task_id], |row| row.get(0)) {
            Ok(d) => d,
            Err(e) => {
                log::error!("SQLite 获取混剪任务 {} 失败: {}", task_id, e);
                return;
            }
        };
        let mut task = match Self::row_to_video_mix_task(&data) {
            Some(t) => t,
            None => return,
        };
        f(&mut task);
        let (new_data, state, progress, _, updated_at) = Self::video_mix_task_to_row(&task);
        if let Err(e) = conn.execute(
            "UPDATE video_mix_tasks SET data = ?1, state = ?2, progress = ?3, updated_at = ?4 WHERE task_id = ?5",
            rusqlite::params![new_data, state, progress, updated_at, task_id],
        ) {
            log::error!("SQLite 更新混剪任务 {} 失败: {}", task_id, e);
        }
    }

    fn delete_video_mix(&self, task_id: &str) -> bool {
        let conn = match self.conn.lock() {
            Ok(c) => c,
            Err(e) => {
                log::error!("SqliteTaskStore Mutex 中毒: {}", e);
                return false;
            }
        };
        match conn.execute(
            "DELETE FROM video_mix_tasks WHERE task_id = ?1",
            rusqlite::params![task_id],
        ) {
            Ok(n) => n > 0,
            Err(e) => {
                log::error!("SQLite 删除混剪任务 {} 失败: {}", task_id, e);
                false
            }
        }
    }
}

#[cfg(feature = "redis")]
mod redis_store {
    use super::TaskStore;
    use redis::AsyncCommands;
    use soma_core::models::{DigitalHumanTaskInfo, ImageStoryTaskInfo, TaskInfo, VideoMixTaskInfo};

    const KEY_PREFIX: &str = "soma:task:";
    const DH_KEY_PREFIX: &str = "soma:dh_task:";
    const IMAGE_STORY_KEY_PREFIX: &str = "soma:image_story_task:";
    const VIDEO_MIX_KEY_PREFIX: &str = "soma:video_mix_task:";

    pub struct RedisTaskStore {
        client: redis::Client,
    }

    impl RedisTaskStore {
        /// 连接 Redis 任务存储（分布式部署场景）
        pub fn new(url: &str) -> Result<Self, String> {
            let client = redis::Client::open(url).map_err(|e| format!("Redis 连接失败: {}", e))?;
            Ok(Self { client })
        }

        fn task_key(task_id: &str) -> String {
            format!("{}{}", KEY_PREFIX, task_id)
        }

        fn index_key() -> String {
            format!("{}__index__", KEY_PREFIX)
        }

        fn dh_task_key(task_id: &str) -> String {
            format!("{}{}", DH_KEY_PREFIX, task_id)
        }

        fn dh_index_key() -> String {
            format!("{}__index__", DH_KEY_PREFIX)
        }

        fn image_story_task_key(task_id: &str) -> String {
            format!("{}{}", IMAGE_STORY_KEY_PREFIX, task_id)
        }

        fn image_story_index_key() -> String {
            format!("{}__index__", IMAGE_STORY_KEY_PREFIX)
        }

        fn video_mix_task_key(task_id: &str) -> String {
            format!("{}{}", VIDEO_MIX_KEY_PREFIX, task_id)
        }

        fn video_mix_index_key() -> String {
            format!("{}__index__", VIDEO_MIX_KEY_PREFIX)
        }

        /// 在临时 current-thread runtime + LocalSet 上阻塞执行异步块
        fn run_blocking<T>(
            &self,
            fut: impl std::future::Future<Output = Result<T, String>>,
        ) -> Option<T> {
            let rt = tokio::runtime::Builder::new_current_thread()
                .enable_all()
                .build()
                .ok()?;
            let local = tokio::task::LocalSet::new();
            let result = local.block_on(&rt, fut);
            result
                .map_err(|e| log::error!("Redis 操作失败: {}", e))
                .ok()
        }

        async fn conn(&self) -> Result<redis::aio::MultiplexedConnection, String> {
            self.client
                .get_multiplexed_async_connection()
                .await
                .map_err(|e| e.to_string())
        }

        async fn generic_create<T: serde::Serialize>(
            &self,
            task: &T,
            id: &str,
            key_prefix: &str,
            index_key: &str,
        ) -> Result<(), String> {
            let mut conn = self.conn().await?;
            let json = serde_json::to_string(task).map_err(|e| e.to_string())?;
            redis::cmd("SET")
                .arg(format!("{}{}", key_prefix, id))
                .arg(&json)
                .exec_async(&mut conn)
                .await
                .map_err(|e| e.to_string())?;
            let _: usize = conn.sadd(index_key, id).await.map_err(|e| e.to_string())?;
            Ok(())
        }

        async fn generic_get<T: serde::de::DeserializeOwned>(
            &self,
            id: &str,
            key_prefix: &str,
        ) -> Result<Option<T>, String> {
            let mut conn = self.conn().await?;
            let json: Option<String> = conn
                .get(format!("{}{}", key_prefix, id))
                .await
                .map_err(|e| e.to_string())?;
            match json {
                Some(j) => serde_json::from_str(&j)
                    .map(Some)
                    .map_err(|e| e.to_string()),
                None => Ok(None),
            }
        }

        async fn generic_get_all<T: serde::de::DeserializeOwned>(
            &self,
            key_prefix: &str,
            index_key: &str,
        ) -> Result<Vec<T>, String> {
            let mut conn = self.conn().await?;
            let ids: Vec<String> = conn.smembers(index_key).await.map_err(|e| e.to_string())?;
            let mut tasks = Vec::new();
            for id in ids {
                let json: Option<String> = conn
                    .get(format!("{}{}", key_prefix, id))
                    .await
                    .map_err(|e| e.to_string())?;
                if let Some(j) = json {
                    if let Ok(task) = serde_json::from_str::<T>(&j) {
                        tasks.push(task);
                    }
                }
            }
            Ok(tasks)
        }

        async fn generic_update<T, F>(&self, id: &str, key_prefix: &str, f: F) -> Result<(), String>
        where
            T: serde::de::DeserializeOwned + serde::Serialize,
            F: FnOnce(&mut T),
        {
            let mut conn = self.conn().await?;
            let json: Option<String> = conn
                .get(format!("{}{}", key_prefix, id))
                .await
                .map_err(|e| e.to_string())?;
            let json = json.ok_or_else(|| format!("任务不存在: {}", id))?;
            let mut task: T = serde_json::from_str(&json).map_err(|e| e.to_string())?;
            f(&mut task);
            let updated = serde_json::to_string(&task).map_err(|e| e.to_string())?;
            redis::cmd("SET")
                .arg(format!("{}{}", key_prefix, id))
                .arg(&updated)
                .exec_async(&mut conn)
                .await
                .map_err(|e| e.to_string())?;
            Ok(())
        }

        async fn generic_delete(
            &self,
            id: &str,
            key_prefix: &str,
            index_key: &str,
        ) -> Result<bool, String> {
            let mut conn = self.conn().await?;
            let removed: i32 = conn
                .del(format!("{}{}", key_prefix, id))
                .await
                .map_err(|e| e.to_string())?;
            let _: usize = conn.srem(index_key, id).await.map_err(|e| e.to_string())?;
            Ok(removed > 0)
        }
    }

    impl TaskStore for RedisTaskStore {
        fn create(&self, task: TaskInfo) {
            let _ = self.run_blocking(self.generic_create(
                &task,
                &task.task_id,
                KEY_PREFIX,
                &Self::index_key(),
            ));
        }

        fn get(&self, task_id: &str) -> Option<TaskInfo> {
            self.run_blocking(self.generic_get(task_id, KEY_PREFIX))
                .flatten()
        }

        fn get_all(&self) -> Vec<TaskInfo> {
            self.run_blocking(self.generic_get_all(KEY_PREFIX, &Self::index_key()))
                .unwrap_or_default()
        }

        fn update(&self, task_id: &str, f: Box<dyn FnOnce(&mut TaskInfo) + Send + 'static>) {
            let _ = self.run_blocking(self.generic_update(
                task_id,
                KEY_PREFIX,
                move |t: &mut TaskInfo| f(t),
            ));
        }

        fn delete(&self, task_id: &str) -> bool {
            self.run_blocking(self.generic_delete(task_id, KEY_PREFIX, &Self::index_key()))
                .unwrap_or(false)
        }

        fn create_dh(&self, task: DigitalHumanTaskInfo) {
            let _ = self.run_blocking(self.generic_create(
                &task,
                &task.task_id,
                DH_KEY_PREFIX,
                &Self::dh_index_key(),
            ));
        }

        fn get_dh(&self, task_id: &str) -> Option<DigitalHumanTaskInfo> {
            self.run_blocking(self.generic_get(task_id, DH_KEY_PREFIX))
                .flatten()
        }

        fn get_all_dh(&self) -> Vec<DigitalHumanTaskInfo> {
            self.run_blocking(self.generic_get_all(DH_KEY_PREFIX, &Self::dh_index_key()))
                .unwrap_or_default()
        }

        fn update_dh(
            &self,
            task_id: &str,
            f: Box<dyn FnOnce(&mut DigitalHumanTaskInfo) + Send + 'static>,
        ) {
            let _ = self.run_blocking(self.generic_update(
                task_id,
                DH_KEY_PREFIX,
                move |t: &mut DigitalHumanTaskInfo| f(t),
            ));
        }

        fn delete_dh(&self, task_id: &str) -> bool {
            self.run_blocking(self.generic_delete(task_id, DH_KEY_PREFIX, &Self::dh_index_key()))
                .unwrap_or(false)
        }

        fn create_image_story(&self, task: ImageStoryTaskInfo) {
            let _ = self.run_blocking(self.generic_create(
                &task,
                &task.task_id,
                IMAGE_STORY_KEY_PREFIX,
                &Self::image_story_index_key(),
            ));
        }

        fn get_image_story(&self, task_id: &str) -> Option<ImageStoryTaskInfo> {
            self.run_blocking(self.generic_get(task_id, IMAGE_STORY_KEY_PREFIX))
                .flatten()
        }

        fn get_all_image_story(&self) -> Vec<ImageStoryTaskInfo> {
            self.run_blocking(
                self.generic_get_all(IMAGE_STORY_KEY_PREFIX, &Self::image_story_index_key()),
            )
            .unwrap_or_default()
        }

        fn update_image_story(
            &self,
            task_id: &str,
            f: Box<dyn FnOnce(&mut ImageStoryTaskInfo) + Send + 'static>,
        ) {
            let _ = self.run_blocking(self.generic_update(
                task_id,
                IMAGE_STORY_KEY_PREFIX,
                move |t: &mut ImageStoryTaskInfo| f(t),
            ));
        }

        fn delete_image_story(&self, task_id: &str) -> bool {
            self.run_blocking(self.generic_delete(
                task_id,
                IMAGE_STORY_KEY_PREFIX,
                &Self::image_story_index_key(),
            ))
            .unwrap_or(false)
        }

        fn create_video_mix(&self, task: VideoMixTaskInfo) {
            let _ = self.run_blocking(self.generic_create(
                &task,
                &task.task_id,
                VIDEO_MIX_KEY_PREFIX,
                &Self::video_mix_index_key(),
            ));
        }

        fn get_video_mix(&self, task_id: &str) -> Option<VideoMixTaskInfo> {
            self.run_blocking(self.generic_get(task_id, VIDEO_MIX_KEY_PREFIX))
                .flatten()
        }

        fn get_all_video_mix(&self) -> Vec<VideoMixTaskInfo> {
            self.run_blocking(
                self.generic_get_all(VIDEO_MIX_KEY_PREFIX, &Self::video_mix_index_key()),
            )
            .unwrap_or_default()
        }

        fn update_video_mix(
            &self,
            task_id: &str,
            f: Box<dyn FnOnce(&mut VideoMixTaskInfo) + Send + 'static>,
        ) {
            let _ = self.run_blocking(self.generic_update(
                task_id,
                VIDEO_MIX_KEY_PREFIX,
                move |t: &mut VideoMixTaskInfo| f(t),
            ));
        }

        fn delete_video_mix(&self, task_id: &str) -> bool {
            self.run_blocking(self.generic_delete(
                task_id,
                VIDEO_MIX_KEY_PREFIX,
                &Self::video_mix_index_key(),
            ))
            .unwrap_or(false)
        }
    }
}

#[cfg(feature = "redis")]
pub use redis_store::RedisTaskStore;
