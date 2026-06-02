use axum::{
    extract::State,
    http::StatusCode,
    response::IntoResponse,
    routing::{get, post},
    Json, Router,
};
use mlua::{Lua, Value};
use serde::{Deserialize, Serialize};
use std::time::Instant;
use tokio::time::{timeout, Duration};
use tracing::{info, warn};

// ── 数据模型 ────────────────────────────────────────────

#[derive(Deserialize, Debug)]
struct RuleRequest {
    lua_script: String,
    context: Option<serde_json::Value>,
    timeout_ms: Option<u64>,
}

#[derive(Serialize)]
struct RuleResponse {
    success: bool,
    result: serde_json::Value,
    message: String,
    execution_time_ms: u64,
}

#[derive(Clone)]
struct AppState;

// ── Rust API —— 注册给 Lua 调用 ─────────────────────────

fn rust_process_pixel(r: u8, g: u8, b: u8, threshold: u8) -> (u8, u8, u8) {
    let brightness = (r as u16 + g as u16 + b as u16) / 3;
    if brightness as u8 > threshold {
        (255, 0, 0)
    } else {
        (r, g, b)
    }
}

fn rust_query_user(user_id: u64) -> String {
    format!("user_{}_from_db", user_id)
}

fn rust_fetch_api(url: String) -> Result<String, String> {
    if url.contains("allowed-domain.com") {
        Ok(format!("Response from: {}", url))
    } else {
        Err("Domain not allowed".to_string())
    }
}

fn register_rust_apis(lua: &Lua) -> mlua::Result<()> {
    let globals = lua.globals();

    let process_pixel = lua.create_function(|_, (_self, r, g, b, t): (Value, u8, u8, u8, u8)| {
        Ok(rust_process_pixel(r, g, b, t))
    })?;
    globals.set("rust_process_pixel", process_pixel)?;

    let query_user = lua.create_function(|_, (_self, id): (Value, u64)| Ok(rust_query_user(id)))?;
    globals.set("rust_query_user", query_user)?;

    let fetch_api = lua.create_function(|_, (_self, url): (Value, String)| {
        rust_fetch_api(url).map_err(|e| mlua::Error::RuntimeError(e))
    })?;
    globals.set("rust_fetch_api", fetch_api)?;

    let log_info = lua.create_function(|_, (_self, msg): (Value, String)| {
        info!("[Lua] {}", msg);
        Ok(())
    })?;
    globals.set("log", log_info)?;

    let rust_mod = lua.create_table()?;
    let version = lua.create_function(|_, ()| Ok(env!("CARGO_PKG_VERSION")))?;
    rust_mod.set("version", version)?;
    globals.set("rust", rust_mod)?;

    Ok(())
}

// ── 安全沙箱 ────────────────────────────────────────────

fn create_sandboxed_lua() -> mlua::Result<Lua> {
    let lua = Lua::new();

    // 禁用危险函数
    lua.globals().set("dofile", Value::Nil)?;
    lua.globals().set("loadfile", Value::Nil)?;
    lua.globals().set("require", Value::Nil)?;

    Ok(lua)
}

// ── JSON ↔ Lua Value 互转 ───────────────────────────────

fn json_to_lua(lua: &Lua, json: &serde_json::Value) -> mlua::Result<Value> {
    match json {
        serde_json::Value::Null => Ok(Value::Nil),
        serde_json::Value::Bool(b) => Ok(Value::Boolean(*b)),
        serde_json::Value::Number(n) => {
            if let Some(i) = n.as_i64() {
                Ok(Value::Integer(i))
            } else if let Some(f) = n.as_f64() {
                Ok(Value::Number(f))
            } else {
                Ok(Value::Nil)
            }
        }
        serde_json::Value::String(s) => Ok(Value::String(lua.create_string(s)?)),
        serde_json::Value::Array(arr) => {
            let table = lua.create_table()?;
            for (i, v) in arr.iter().enumerate() {
                table.set(i + 1, json_to_lua(lua, v)?)?;
            }
            Ok(Value::Table(table))
        }
        serde_json::Value::Object(obj) => {
            let table = lua.create_table()?;
            for (k, v) in obj {
                table.set(k.as_str(), json_to_lua(lua, v)?)?;
            }
            Ok(Value::Table(table))
        }
    }
}

fn lua_value_to_json(value: &Value) -> serde_json::Value {
    match value {
        Value::Nil => serde_json::Value::Null,
        Value::Boolean(b) => serde_json::Value::Bool(*b),
        Value::Integer(i) => serde_json::json!(i),
        Value::Number(f) => serde_json::json!(f),
        Value::String(s) => {
            serde_json::Value::String(s.to_str().map(|b| b.to_string()).unwrap_or_default())
        }
        Value::Table(table) => {
            if let Ok(seq_len) = table.len() {
                let mut arr = Vec::with_capacity(seq_len as usize);
                for i in 1..=seq_len {
                    let val = table.get::<Value>(i).unwrap_or(Value::Nil);
                    arr.push(lua_value_to_json(&val));
                }
                if !arr.is_empty() {
                    return serde_json::Value::Array(arr);
                }
            }
            let mut map = serde_json::Map::new();
            for pair in table.pairs::<String, Value>() {
                if let Ok((k, v)) = pair {
                    map.insert(k, lua_value_to_json(&v));
                }
            }
            serde_json::Value::Object(map)
        }
        _ => serde_json::Value::String(format!("{:?}", value)),
    }
}

// ── 脚本执行核心 ────────────────────────────────────────

async fn execute_lua_script(
    script: &str,
    context: Option<serde_json::Value>,
    timeout_ms: u64,
) -> Result<(serde_json::Value, u64), String> {
    let start = Instant::now();
    let script = script.to_string(); // 克隆为 owned 数据以满足 'static 生命周期

    //拿到lua代码后，创建一个沙箱环境，并注册一些 Rust API 供 Lua 调用
    let lua = create_sandboxed_lua().map_err(|e| format!("Lua env error: {}", e))?;
    register_rust_apis(&lua).map_err(|e| format!("Register API: {}", e))?;

    //提取器
    if let Some(ctx) = context {
        let ctx_value =
            json_to_lua(&lua, &ctx).map_err(|e| format!("Context injection: {}", e))?;
        lua.globals()
            .set("ctx", ctx_value)
            .map_err(|e| format!("Set ctx: {}", e))?;
    }

    //执行拿到结果
    let exec_future = tokio::task::spawn_blocking(move || {
        let result: mlua::Result<Value> = lua.load(&script).eval();
        result.map(|v| lua_value_to_json(&v))
    });

    match timeout(Duration::from_millis(timeout_ms), exec_future).await {
        Err(_) => Err(format!("Script timed out after {}ms", timeout_ms)),
        Ok(Err(e)) => Err(format!("Task join error: {}", e)),
        Ok(Ok(Err(e))) => Err(format!("Lua error: {}", e)),
        Ok(Ok(Ok(v))) => {
            let elapsed = start.elapsed().as_millis() as u64;
            Ok((v, elapsed))
        }
    }
}

// ── Axum 路由 ────────────────────────────────────────────

async fn execute_rule(
    State(_): State<AppState>,
    Json(payload): Json<RuleRequest>,
) -> impl IntoResponse {
    info!("收到请求 —— 脚本: {} bytes", payload.lua_script.len());

    let t = payload.timeout_ms.unwrap_or(5000).min(30000);

    match execute_lua_script(&payload.lua_script, payload.context, t).await {
        Ok((result, elapsed)) => (
            StatusCode::OK,
            Json(RuleResponse {
                success: true,
                result,
                message: "执行成功".to_string(),
                execution_time_ms: elapsed,
            }),
        ),
        Err(msg) => {
            warn!("执行失败: {}", msg);
            (
                StatusCode::BAD_REQUEST,
                Json(RuleResponse {
                    success: false,
                    result: serde_json::Value::Null,
                    message: msg,
                    execution_time_ms: 0,
                }),
            )
        }
    }
}

async fn health() -> impl IntoResponse {
    Json(serde_json::json!({ "status": "ok" }))
}

#[tokio::main]
async fn main() {
    tracing_subscriber::fmt::init();

    let app = Router::new()
        .route("/execute", post(execute_rule))
        .route("/health", get(health))
        .with_state(AppState {});

    let addr = "0.0.0.0:3001";
    info!("Lua 规则引擎启动: http://{}", addr);

    let listener = tokio::net::TcpListener::bind(addr).await.unwrap();
    axum::serve(listener, app).await.unwrap();
}
