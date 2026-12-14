use crate::catalog::*;
use super::*;

impl UserProfileStore for PgCatalog {
    fn get_user_extra(&self, user_id: String) -> CatalogFuture<'_, UserProfileExtra> {
        Box::pin(async move {
            let row = sqlx::query_as::<_, (JsonValue, Option<String>)>(
                "SELECT role_ids, dept_id FROM forge_user_extras WHERE user_id = $1",
            )
            .bind(&user_id)
            .fetch_optional(self.db.pool())
            .await
            .map_err(map)?;
            match row {
                Some((role_ids, dept_id)) => Ok(UserProfileExtra {
                    role_ids: serde_json::from_value(role_ids).map_err(|e| e.to_string())?,
                    dept_id,
                }),
                None => Ok(UserProfileExtra {
                    role_ids: Vec::new(),
                    dept_id: None,
                }),
            }
        })
    }
    fn set_user_extra(&self, user_id: String, extra: UserProfileExtra) -> CatalogFuture<'_, ()> {
        Box::pin(async move {
            sqlx::query(
                "INSERT INTO forge_user_extras (user_id, role_ids, dept_id)
                 VALUES ($1,$2,$3)
                 ON CONFLICT (user_id) DO UPDATE SET
                    role_ids = EXCLUDED.role_ids,
                    dept_id = EXCLUDED.dept_id",
            )
            .bind(&user_id)
            .bind(json!(extra.role_ids))
            .bind(&extra.dept_id)
            .execute(self.db.pool())
            .await
            .map_err(map)?;
            Ok(())
        })
    }
    fn list_user_extras(&self) -> CatalogFuture<'_, Vec<(String, UserProfileExtra)>> {
        Box::pin(async move {
            let rows = sqlx::query_as::<_, (String, JsonValue, Option<String>)>(
                "SELECT user_id, role_ids, dept_id FROM forge_user_extras ORDER BY user_id",
            )
            .fetch_all(self.db.pool())
            .await
            .map_err(map)?;
            let mut out = Vec::with_capacity(rows.len());
            for (user_id, role_ids, dept_id) in rows {
                out.push((
                    user_id,
                    UserProfileExtra {
                        role_ids: serde_json::from_value(role_ids).map_err(|e| e.to_string())?,
                        dept_id,
                    },
                ));
            }
            Ok(out)
        })
    }
}
