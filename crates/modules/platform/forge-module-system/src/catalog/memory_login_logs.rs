use super::*;

impl LoginLogStore for MemoryCatalog {
    fn append_login_log(&self, log: LoginLogRecord) -> CatalogFuture<'_, ()> {
        Box::pin(async move {
            let mut g = self.inner.lock().expect("poison");
            g.login_logs.insert(0, log);
            if g.login_logs.len() > 2000 {
                g.login_logs.truncate(2000);
            }
            Ok(())
        })
    }
    fn list_login_logs(&self) -> CatalogFuture<'_, Vec<LoginLogRecord>> {
        Box::pin(async move { Ok(self.inner.lock().expect("poison").login_logs.clone()) })
    }
}
