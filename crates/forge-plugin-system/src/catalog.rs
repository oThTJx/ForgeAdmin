//! In-process system catalog (roles/menus/org/dicts/params/login logs).

use serde::{Deserialize, Serialize};
use serde_json::Value;
use std::collections::HashMap;
use std::sync::{Arc, Mutex};

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct RoleRecord {
    pub id: String,
    pub name: String,
    pub permissions: Vec<String>,
    pub menu_ids: Vec<String>,
    pub remark: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct MenuRecord {
    pub id: String,
    pub parent_id: Option<String>,
    pub title: String,
    pub path: Option<String>,
    pub component_key: Option<String>,
    pub permission: Option<String>,
    pub menu_type: String,
    pub sort: i32,
    pub visible: bool,
    pub plugin_id: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct DeptRecord {
    pub id: String,
    pub parent_id: Option<String>,
    pub name: String,
    pub sort: i32,
    pub status: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct DictTypeRecord {
    pub id: String,
    pub code: String,
    pub name: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct DictItemRecord {
    pub id: String,
    pub type_code: String,
    pub label: String,
    pub value: String,
    pub sort: i32,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ParamRecord {
    pub id: String,
    pub key: String,
    pub value: String,
    pub remark: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct LoginLogRecord {
    pub id: String,
    pub username: String,
    pub user_id: Option<String>,
    pub success: bool,
    pub message: String,
    pub at_unix: u64,
    pub entry: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct UserProfileExtra {
    pub role_ids: Vec<String>,
    pub dept_id: Option<String>,
}

#[derive(Default)]
struct Inner {
    roles: HashMap<String, RoleRecord>,
    menus: HashMap<String, MenuRecord>,
    depts: HashMap<String, DeptRecord>,
    dict_types: HashMap<String, DictTypeRecord>,
    dict_items: HashMap<String, DictItemRecord>,
    params: HashMap<String, ParamRecord>,
    login_logs: Vec<LoginLogRecord>,
    user_extras: HashMap<String, UserProfileExtra>,
}

#[derive(Clone, Default)]
pub struct SystemCatalog {
    inner: Arc<Mutex<Inner>>,
}

impl SystemCatalog {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn shared() -> Arc<Self> {
        Arc::new(Self::new())
    }

    // —— roles ——
    pub fn list_roles(&self) -> Vec<RoleRecord> {
        let g = self.inner.lock().expect("poison");
        let mut v: Vec<_> = g.roles.values().cloned().collect();
        v.sort_by(|a, b| a.name.cmp(&b.name));
        v
    }

    pub fn get_role(&self, id: &str) -> Option<RoleRecord> {
        self.inner.lock().expect("poison").roles.get(id).cloned()
    }

    pub fn save_role(&self, role: RoleRecord) {
        self.inner
            .lock()
            .expect("poison")
            .roles
            .insert(role.id.clone(), role);
    }

    pub fn delete_role(&self, id: &str) -> bool {
        self.inner.lock().expect("poison").roles.remove(id).is_some()
    }

    // —— menus ——
    pub fn list_menus(&self) -> Vec<MenuRecord> {
        let g = self.inner.lock().expect("poison");
        let mut v: Vec<_> = g.menus.values().cloned().collect();
        v.sort_by(|a, b| a.sort.cmp(&b.sort).then(a.id.cmp(&b.id)));
        v
    }

    pub fn get_menu(&self, id: &str) -> Option<MenuRecord> {
        self.inner.lock().expect("poison").menus.get(id).cloned()
    }

    pub fn save_menu(&self, menu: MenuRecord) {
        self.inner
            .lock()
            .expect("poison")
            .menus
            .insert(menu.id.clone(), menu);
    }

    pub fn delete_menu(&self, id: &str) -> bool {
        self.inner.lock().expect("poison").menus.remove(id).is_some()
    }

    pub fn upsert_menu_seed(&self, menu: MenuRecord) {
        let mut g = self.inner.lock().expect("poison");
        g.menus.entry(menu.id.clone()).or_insert(menu);
    }

    // —— depts ——
    pub fn list_depts(&self) -> Vec<DeptRecord> {
        let g = self.inner.lock().expect("poison");
        let mut v: Vec<_> = g.depts.values().cloned().collect();
        v.sort_by(|a, b| a.sort.cmp(&b.sort).then(a.name.cmp(&b.name)));
        v
    }

    pub fn save_dept(&self, dept: DeptRecord) {
        self.inner
            .lock()
            .expect("poison")
            .depts
            .insert(dept.id.clone(), dept);
    }

    pub fn delete_dept(&self, id: &str) -> bool {
        self.inner.lock().expect("poison").depts.remove(id).is_some()
    }

    // —— dicts ——
    pub fn list_dict_types(&self) -> Vec<DictTypeRecord> {
        let g = self.inner.lock().expect("poison");
        let mut v: Vec<_> = g.dict_types.values().cloned().collect();
        v.sort_by(|a, b| a.code.cmp(&b.code));
        v
    }

    pub fn save_dict_type(&self, row: DictTypeRecord) {
        self.inner
            .lock()
            .expect("poison")
            .dict_types
            .insert(row.id.clone(), row);
    }

    pub fn delete_dict_type(&self, id: &str) -> bool {
        self.inner
            .lock()
            .expect("poison")
            .dict_types
            .remove(id)
            .is_some()
    }

    pub fn list_dict_items(&self, type_code: Option<&str>) -> Vec<DictItemRecord> {
        let g = self.inner.lock().expect("poison");
        let mut v: Vec<_> = g
            .dict_items
            .values()
            .filter(|i| type_code.map(|c| i.type_code == c).unwrap_or(true))
            .cloned()
            .collect();
        v.sort_by(|a, b| a.sort.cmp(&b.sort).then(a.label.cmp(&b.label)));
        v
    }

    pub fn save_dict_item(&self, row: DictItemRecord) {
        self.inner
            .lock()
            .expect("poison")
            .dict_items
            .insert(row.id.clone(), row);
    }

    pub fn delete_dict_item(&self, id: &str) -> bool {
        self.inner
            .lock()
            .expect("poison")
            .dict_items
            .remove(id)
            .is_some()
    }

    // —— params ——
    pub fn list_params(&self) -> Vec<ParamRecord> {
        let g = self.inner.lock().expect("poison");
        let mut v: Vec<_> = g.params.values().cloned().collect();
        v.sort_by(|a, b| a.key.cmp(&b.key));
        v
    }

    pub fn save_param(&self, row: ParamRecord) {
        self.inner
            .lock()
            .expect("poison")
            .params
            .insert(row.id.clone(), row);
    }

    pub fn delete_param(&self, id: &str) -> bool {
        self.inner
            .lock()
            .expect("poison")
            .params
            .remove(id)
            .is_some()
    }

    // —— login logs ——
    pub fn append_login_log(&self, log: LoginLogRecord) {
        let mut g = self.inner.lock().expect("poison");
        g.login_logs.insert(0, log);
        if g.login_logs.len() > 2000 {
            g.login_logs.truncate(2000);
        }
    }

    pub fn list_login_logs(&self) -> Vec<LoginLogRecord> {
        self.inner.lock().expect("poison").login_logs.clone()
    }

    // —— user extras ——
    pub fn get_user_extra(&self, user_id: &str) -> UserProfileExtra {
        self.inner
            .lock()
            .expect("poison")
            .user_extras
            .get(user_id)
            .cloned()
            .unwrap_or(UserProfileExtra {
                role_ids: Vec::new(),
                dept_id: None,
            })
    }

    pub fn set_user_extra(&self, user_id: &str, extra: UserProfileExtra) {
        self.inner
            .lock()
            .expect("poison")
            .user_extras
            .insert(user_id.to_string(), extra);
    }

    pub fn permissions_for_roles(&self, role_ids: &[String]) -> Vec<String> {
        let g = self.inner.lock().expect("poison");
        let mut set = Vec::new();
        for id in role_ids {
            if let Some(role) = g.roles.get(id) {
                for p in &role.permissions {
                    if !set.iter().any(|x| x == p) {
                        set.push(p.clone());
                    }
                }
            }
        }
        set
    }

    pub fn dashboard_stats(&self, user_count: usize, session_count: usize) -> Value {
        let g = self.inner.lock().expect("poison");
        let today = forge_auth::unix_now() / 86_400;
        let login_today = g
            .login_logs
            .iter()
            .filter(|l| l.success && l.at_unix / 86_400 == today)
            .count();
        serde_json::json!({
            "users": user_count,
            "roles": g.roles.len(),
            "menus": g.menus.len(),
            "sessions": session_count,
            "login_today": login_today,
            "login_logs": g.login_logs.len(),
        })
    }
}
