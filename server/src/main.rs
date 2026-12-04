//! Serves one tenant, stored in `data/<PLINKO_TENANT>` under the working directory.

// modules {{{
use std::{path::PathBuf, sync::Arc};

use plinko::{
    common::short_id::ShortId,
    example,
    multitenancy::{
        tenant::Tenant,
        user::{Role, TenantLoginUser},
    },
    net::{actor, http},
    store::{self, Store},
};
// }}}

// helpers {{{
fn setting(name: &str) -> Option<String> {
    std::env::var(name).ok().filter(|v| !v.is_empty())
}

fn required(name: &str) -> String {
    setting(name).unwrap_or_else(|| panic!("{name} is needed"))
}
// }}}

// main {{{
#[tokio::main]
async fn main() {
    let name = required("PLINKO_TENANT");
    let dir = store::tenant_dir(&name).unwrap_or_else(|e| panic!("{e}"));
    std::fs::create_dir_all(&dir).expect("the tenant's folder is made");
    let store = Arc::new(Store::open(&dir.join("tenant.db")).expect("the database opens"));
    if store.is_empty().expect("the database reads") {
        // read first, as a tenant made without it could never be logged into
        let password = required("PLINKO_ADMIN_PASSWORD");
        let admin = TenantLoginUser::new(
            "Admin".to_string(),
            required("PLINKO_ADMIN_EMAIL"),
            Role::Admin,
        );
        let id = *admin.id();
        let today = chrono::Utc::now().date_naive();
        if setting("PLINKO_EXAMPLE").is_some() {
            example::rover(&store, name, admin, &password, today).expect("the example saves");
        } else {
            let tenant = Tenant::new_with_login(ShortId::new(), name, today, admin);
            store.create(&tenant).expect("the tenant saves");
            store
                .set_password(id, &password)
                .expect("the password saves");
        }
    }
    let handle = actor::start(store).expect("the tenant loads");
    // a tenant that was down over midnight catches up on its clock
    let _ = handle.commands.send(actor::Command::Tick);
    let files = PathBuf::from(setting("PLINKO_FILES").unwrap_or("client/dist".to_string()));
    let secure = setting("PLINKO_INSECURE_COOKIES").is_none();
    let app = http::router(handle, files.is_dir().then_some(files), secure);
    let listen = setting("PLINKO_LISTEN").unwrap_or("0.0.0.0:3000".to_string());
    let listener = tokio::net::TcpListener::bind(&listen)
        .await
        .expect("the address binds");
    eprintln!("listening on http://{listen}");
    // an update and its answer are small writes in a row, which would otherwise wait on the
    // other end's delayed acknowledgement
    let listener = axum::serve::ListenerExt::tap_io(listener, |tcp| {
        let _ = tcp.set_nodelay(true);
    });
    axum::serve(listener, app).await.expect("the server runs");
}
// }}}
