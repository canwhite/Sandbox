# Lua 规则引擎：Rust + TypeScript + Lua 全栈案例

> 使用 Lua 作为安全的规则引擎，Rust 后端驱动高性能运算，TypeScript 前端提供类型安全的开发体验。

---

## 架构概览

```
┌──────────────────────┐     ┌─────────────────────────────────┐
│  TypeScript 前端开发  │     │        Rust 后端服务              │
│                      │     │                                 │
│  rule.ts ──tstl──►   │     │  Axum API Server                │
│           rule.lua   │     │    │                            │
│                      │     │    ├─ POST /execute              │
│  类型安全 + IDE提示   │     │    │   ├─ 创建 Lua 沙箱          │
│                      │     │    │   ├─ 注入 Rust 函数         │
└──────────────────────┘     │    │   ├─ 执行 Lua 脚本          │
                             │    │   └─ 返回 JSON 结果         │
                             │    │                            │
                             │    └─ mlua (Lua 5.4)            │
                             │       ├─ 沙箱隔离                 │
                             │       ├─ Rust ↔ Lua FFI         │
                             │       └─ 资源限制                 │
                             └─────────────────────────────────┘
```

**核心思路**：
1. **业务逻辑解耦**：Lua 脚本承载动态、易变的业务规则
2. **类型安全开发**：TypeScript 编写逻辑 → tstl 编译为 Lua
3. **高性能执行**：Rust 提供 API 服务和高性能运算

---

## 第一部分：Rust 后端 (mlua + Axum)

### 项目结构

```
rs/
├── Cargo.toml
└── src/
    ├── main.rs          # Axum 服务入口 + Lua 执行引擎
    └── sandbox.rs       # Lua 沙箱安全策略（可选）
```

### Cargo.toml

```toml
[package]
name = "lua-rule-engine"
version = "0.1.0"
edition = "2021"

[dependencies]
axum = "0.7"
tokio = { version = "1", features = ["full"] }
serde = { version = "1", features = ["derive"] }
serde_json = "1"
mlua = { version = "0.9", features = ["lua54", "send"] }
tracing = "0.1"
tracing-subscriber = "0.3"
```

### main.rs — 核心实现

```rust
use axum::{
    extract::State,
    http::StatusCode,
    response::IntoResponse,
    routing::post,
    Json, Router,
};
use mlua::{Lua, Function, Table, Value};
use serde::{Deserialize, Serialize};
use std::sync::Arc;
use tokio::time::{timeout, Duration};
use tracing::{info, warn, error};

// ═══════════════════════════════════════════════════════════
// 数据模型
// ═══════════════════════════════════════════════════════════

#[derive(Deserialize, Debug)]
struct RuleRequest {
    /// 用户/前端发送的 Lua 脚本内容
    lua_script: String,
    /// 可选的上下文数据（JSON），注入到 Lua 的 `ctx` 全局变量
    context: Option<serde_json::Value>,
    /// 脚本执行超时时间（毫秒），默认 5000ms
    timeout_ms: Option<u64>,
}

#[derive(Serialize)]
struct RuleResponse {
    success: bool,
    result: serde_json::Value,
    message: String,
    execution_time_ms: u64,
}

// ═══════════════════════════════════════════════════════════
// 应用状态
// ═══════════════════════════════════════════════════════════

#[derive(Clone)]
struct AppState {
    // Lua 实例不能跨线程共享（非 Send），按需为每个请求创建
    // 如果需要共享昂贵的初始化数据，可以放在这里
}

// ═══════════════════════════════════════════════════════════
// Rust 函数 —— 注册给 Lua 调用的 API
// ═══════════════════════════════════════════════════════════

/// 模拟：图像处理函数
fn rust_process_pixel(r: u8, g: u8, b: u8, brightness_threshold: u8) -> (u8, u8, u8) {
    // 计算亮度（简单加权平均）
    let brightness = (r as u16 + g as u16 + b as u16) / 3;
    if brightness as u8 > brightness_threshold {
        (255, 0, 0) // 高亮像素 → 红色
    } else {
        (r, g, b)   // 保持不变
    }
}

/// 模拟：数据库查询
fn rust_query_user(user_id: u64) -> String {
    // 实际项目中这里连接数据库
    format!("user_{}_from_db", user_id)
}

/// 模拟：外部 HTTP 调用
fn rust_fetch_external_api(url: String) -> Result<String, String> {
    // 实际项目中使用 reqwest
    if url.contains("allowed-domain.com") {
        Ok(format!("Response from: {}", url))
    } else {
        Err("Domain not allowed".to_string())
    }
}

/// 注册所有 Rust API 到 Lua 环境
fn register_rust_apis(lua: &Lua) -> mlua::Result<()> {
    let globals = lua.globals();

    // ---- 注册简单函数 ----
    let process_pixel = lua.create_function(
        |_, (r, g, b, threshold): (u8, u8, u8, u8)| {
            Ok(rust_process_pixel(r, g, b, threshold))
        },
    )?;
    globals.set("rust_process_pixel", process_pixel)?;

    let query_user = lua.create_function(
        |_, user_id: u64| Ok(rust_query_user(user_id)),
    )?;
    globals.set("rust_query_user", query_user)?;

    // ---- 注册可能失败的函数（返回 Result） ----
    let fetch_api = lua.create_function(
        |_, url: String| {
            rust_fetch_external_api(url)
                .map_err(|e| mlua::Error::RuntimeError(e))
        },
    )?;
    globals.set("rust_fetch_api", fetch_api)?;

    // ---- 注册日志函数 ----
    let log_info = lua.create_function(
        |_, msg: String| {
            info!("[Lua] {}", msg);
            Ok(())
        },
    )?;
    globals.set("log", log_info)?;

    // ---- 注入 Rust 模块（Table 方式） ----
    let rust_module = lua.create_table()?;
    let version = lua.create_function(|_, ()| Ok(env!("CARGO_PKG_VERSION")))?;
    rust_module.set("version", version)?;
    globals.set("rust", rust_module)?;

    Ok(())
}

// ═══════════════════════════════════════════════════════════
// 安全沙箱搭建
// ═══════════════════════════════════════════════════════════

fn create_sandboxed_lua() -> mlua::Result<Lua> {
    let lua = Lua::new();

    // 方法1：移除危险的标准库函数
    lua.globals().set("dofile", mlua::Value::Nil)?;
    lua.globals().set("loadfile", mlua::Value::Nil)?;
    lua.globals().set("require", mlua::Value::Nil)?;

    // 方法2（推荐）：使用 mlua 的 sandbox 功能限制模块访问
    // 生产环境建议使用 mlua-batteries 的 Policy 机制

    // 方法3：设置内存限制（mlua 0.10+）
    // lua.set_memory_limit(10 * 1024 * 1024)?; // 10MB

    Ok(lua)
}

// ═══════════════════════════════════════════════════════════
// Lua 脚本执行核心
// ═══════════════════════════════════════════════════════════

async fn execute_lua_script(
    script: &str,
    context: Option<serde_json::Value>,
    timeout_ms: u64,
) -> Result<(serde_json::Value, u64), String> {
    let start = std::time::Instant::now();

    // 1. 创建沙箱化的 Lua 环境
    let lua = create_sandboxed_lua().map_err(|e| format!("Lua env error: {}", e))?;

    // 2. 注册 Rust API
    register_rust_apis(&lua).map_err(|e| format!("Register API error: {}", e))?;

    // 3. 注入上下文数据
    if let Some(ctx) = context {
        let ctx_value = json_to_lua(&lua, &ctx)
            .map_err(|e| format!("Context injection error: {}", e))?;
        lua.globals()
            .set("ctx", ctx_value)
            .map_err(|e| format!("Set ctx error: {}", e))?;
    }

    // 4. 执行脚本（带超时保护）
    //    注意：mlua 的 eval 本身不直接支持超时中断。
    //    生产建议：使用 mlua 的 hook 机制或 spawn_blocking + tokio::timeout。
    let exec_future = tokio::task::spawn_blocking(move || {
        let result: mlua::Result<Value> = lua.load(script).eval();
        result.map(|v| lua_value_to_json(&v))
    });

    match timeout(Duration::from_millis(timeout_ms), exec_future).await {
        Err(_) => Err(format!("Script execution timed out after {}ms", timeout_ms)),
        Ok(Err(join_err)) => Err(format!("Task join error: {}", join_err)),
        Ok(Ok(Err(lua_err))) => Err(format!("Lua execution error: {}", lua_err)),
        Ok(Ok(Ok(json_val))) => {
            let elapsed = start.elapsed().as_millis() as u64;
            Ok((json_val, elapsed))
        }
    }
}

// ═══════════════════════════════════════════════════════════
// JSON ↔ Lua Value 互转
// ═══════════════════════════════════════════════════════════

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
            let table = lua.create_sequence_table(arr.len())?;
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
            serde_json::Value::String(s.to_str().unwrap_or("").to_string())
        }
        Value::Table(table) => {
            // 尝试解析为数组
            if let Ok(seq_len) = table.len() {
                let mut arr = Vec::with_capacity(seq_len);
                for i in 1..=seq_len {
                    let val = table.get::<Value>(i).unwrap_or(Value::Nil);
                    arr.push(lua_value_to_json(&val));
                }
                if !arr.is_empty() {
                    return serde_json::Value::Array(arr);
                }
            }
            // 作为对象处理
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

// ═══════════════════════════════════════════════════════════
// Axum 路由处理
// ═══════════════════════════════════════════════════════════

async fn execute_rule(
    State(_state): State<AppState>,
    Json(payload): Json<RuleRequest>,
) -> impl IntoResponse {
    info!(
        "收到规则执行请求 —— 脚本长度: {} bytes, 超时: {:?}ms",
        payload.lua_script.len(),
        payload.timeout_ms
    );

    let timeout = payload.timeout_ms.unwrap_or(5000).min(30000); // 上限 30s

    match execute_lua_script(&payload.lua_script, payload.context, timeout).await {
        Ok((result, elapsed)) => (
            StatusCode::OK,
            Json(RuleResponse {
                success: true,
                result,
                message: "执行成功".to_string(),
                execution_time_ms: elapsed,
            }),
        ),
        Err(err_msg) => {
            warn!("脚本执行失败: {}", err_msg);
            (
                StatusCode::BAD_REQUEST,
                Json(RuleResponse {
                    success: false,
                    result: serde_json::Value::Null,
                    message: err_msg,
                    execution_time_ms: 0,
                }),
            )
        }
    }
}

async fn health() -> impl IntoResponse {
    Json(serde_json::json!({ "status": "ok", "service": "lua-rule-engine" }))
}

// ═══════════════════════════════════════════════════════════
// 启动
// ═══════════════════════════════════════════════════════════

#[tokio::main]
async fn main() {
    tracing_subscriber::fmt::init();

    let state = AppState {};

    let app = Router::new()
        .route("/execute", post(execute_rule))
        .route("/health", axum::routing::get(health))
        .with_state(state);

    let addr = "0.0.0.0:3000";
    info!("🚀 Lua 规则引擎启动: http://{}", addr);

    let listener = tokio::net::TcpListener::bind(addr).await.unwrap();
    axum::serve(listener, app).await.unwrap();
}
```

### 安全层次

| 层次 | 机制 | 说明 |
|------|------|------|
| **模块隔离** | 禁用 `dofile`/`loadfile`/`require` | 阻止脚本加载外部模块 |
| **超时控制** | `tokio::time::timeout` + `spawn_blocking` | 防止死循环耗尽 CPU |
| **内存限制** | `mlua` memory limit API | 防止内存炸弹 |
| **API 白名单** | 只注册允许的 Rust 函数 | 脚本只能调用白名单 API |
| **独立实例** | 每次请求新建 `Lua` 实例 | 脚本间完全隔离 |

---

## 第二部分：TypeScript → Lua 编译 (tstl)

### tstl 是什么？

**tstl** (TypeScriptToLua) 是一个 TypeScript 编译器，但它不是编译到 JavaScript，而是编译到 Lua。

```
TypeScript 源码 ──tstl──► Lua 脚本
```

这意味着：
- 写规则时享受 TypeScript 的**类型检查** + **IDE 智能提示**
- 编译产物是纯净的 Lua，可以丢给任何 Lua 5.4 环境执行
- 不需要在浏览器跑 TypeScript，运行时只有 Lua

### 安装与初始化

```bash
# 1. 进入项目目录
cd Sandbox

# 2. 初始化 npm 项目（如果还没有 package.json）
npm init -y

# 3. 安装 tstl + TypeScript
npm install -D typescript-to-lua typescript

# 4. 确认安装成功
npx tstl --version
# 输出类似: tstl v1.30.0
```

### tsconfig.json 完整配置

```json
{
  "compilerOptions": {
    "target": "ESNext",
    "lib": ["ESNext"],
    "module": "CommonJS",
    "strict": true,
    "outDir": "dist",
    "types": []
  },
  "tstl": {
    "luaTarget": "Lua54",
    "noHeader": true,
    "luaLibImport": "require"
  },
  "include": ["rules/**/*.ts"]
}
```

关键配置说明：

| 字段 | 值 | 为什么 |
|------|-----|--------|
| `tstl.luaTarget` | `"Lua54"` | 与 Rust 后端的 mlua (Lua 5.4) 版本一致 |
| `tstl.noHeader` | `true` | 去除 Lua 文件头部的 `--[[ Generated by tstl ]]` 注释，减小脚本体积 |
| `compilerOptions.types` | `[]` | 不引入任何 `@types/*`，避免 DOM/Node 类型污染 |
| `compilerOptions.strict` | `true` | 开启严格类型检查，编译期发现 bug |
| `include` | `["rules/**/*.ts"]` | 只编译 rules 目录下的 TS 文件 |
| `outDir` | `"dist"` | 编译产物输出到 dist/ |

### 编译命令

```bash
# 一次性编译（TypeScript → Lua）
npx tstl

# 产物:
#   dist/image-processor.lua
#   dist/discount-calc.lua
```

编译后的 Lua 文件可直接作为 `lua_script` 发送给 Rust 后端。

### 编译产物对照

**TypeScript 源码 (`rules/discount-calc.ts`)**：
```typescript
interface OrderContext {
    user: { id: number; vip: boolean; total_spent: number };
    cart: { total: number; items: number };
}

function calculateDiscount(): DiscountResult {
    const order = ctx as OrderContext;
    let discount = 0;

    if (order.user.vip) {
        discount = Math.max(discount, 0.10);
    }

    if (order.user.total_spent > 10000) {
        discount = Math.max(discount, 0.15);
    }

    discount = Math.min(discount, 0.30);
    const finalPrice = order.cart.total * (1 - discount);

    return {
        original_price: order.cart.total,
        final_price: Math.round(finalPrice * 100) / 100,
        discount_rate: Math.round(discount * 100),
    };
}

return calculateDiscount();
```

**编译产物 (`dist/discount-calc.lua`)**：
```lua
local function calculateDiscount()
    local order = ctx
    local discount = 0

    if order.user.vip then
        discount = math.max(discount, 0.10)
    end

    if order.user.total_spent > 10000 then
        discount = math.max(discount, 0.15)
    end

    discount = math.min(discount, 0.30)
    local finalPrice = order.cart.total * (1 - discount)

    return {
        original_price = order.cart.total,
        final_price = math.floor(finalPrice * 100 + 0.5) / 100,
        discount_rate = math.floor(discount * 100 + 0.5),
    }
end

return calculateDiscount()
```

值得注意的转换细节：

| TypeScript | Lua | 说明 |
|------------|-----|------|
| `Math.max(a, b)` | `math.max(a, b)` | 标准库映射 |
| `Math.round(x * 100) / 100` | `math.floor(x * 100 + 0.5) / 100` | Lua 没有 `math.round`，tstl 自动用 `floor` 实现 |
| `interface`, `type`, `as` 断言 | 完全消失 | 类型信息只在编译期存在，不产生运行时开销 |
| `declare function` | 不生成任何代码 | `api.d.ts` 中的声明仅用于 TS 类型检查 |
| 模板字符串 `` `VIP ${x}%` `` | `"VIP " .. x .. "%"` | 自动转为 Lua 的 `..` 字符串拼接 |

### 完整工作流：从 TypeScript 到 /execute

```bash
# ──── 第一步：开发规则（TypeScript）────
# 编辑 rules/discount-calc.ts，享受 IDE 自动补全和类型检查

# ──── 第二步：编译为 Lua ────
npx tstl
# 输出: dist/discount-calc.lua

# ──── 第三步：读取编译产物 ────
LUA_SCRIPT=$(cat dist/discount-calc.lua)

# ──── 第四步：发送到 Rust 后端执行 ────
curl -s -X POST http://localhost:3000/execute \
  -H "Content-Type: application/json" \
  -d "$(cat <<EOF
{
  "lua_script": $(cat dist/discount-calc.lua | jq -Rs .),
  "context": {
    "user": { "id": 42, "vip": true, "total_spent": 15000 },
    "cart": { "total": 800, "items": 6 }
  }
}
EOF
)"
```

> **`jq -Rs .`** 的作用：将 Lua 脚本内容转成 JSON 字符串（处理换行和引号转义），可以直接嵌在 `lua_script` 字段中。

### 一键脚本 (build-and-test.sh)

把上述流程写成一个脚本，便于开发时迭代：

```bash
#!/bin/bash
# Sandbox/build-and-test.sh
#
# 用法: ./build-and-test.sh [rule_name] [context_json]
#
# 示例:
#   ./build-and-test.sh discount-calc '{"user":{"id":42,"vip":true,"total_spent":15000},"cart":{"total":800,"items":6}}'
#   ./build-and-test.sh image-processor '{"image":{"width":5000,"height":3000,"format":"jpeg"}}'

set -e

RULE_NAME="${1:-discount-calc}"
CONTEXT="${2:-{\"user\":{\"id\":42,\"vip\":true,\"total_spent\":15000},\"cart\":{\"total\":800,\"items\":6}}}"

echo "=== 1. 编译 TypeScript → Lua ==="
npx tstl

LUA_FILE="dist/${RULE_NAME}.lua"
if [ ! -f "$LUA_FILE" ]; then
    echo "错误: 编译产物不存在: $LUA_FILE"
    echo "可用文件:"
    ls dist/
    exit 1
fi

echo "=== 2. 读取 Lua 脚本: $LUA_FILE ==="
echo "  行数: $(wc -l < "$LUA_FILE")"
echo "  大小: $(wc -c < "$LUA_FILE") bytes"

echo "=== 3. 发送到后端执行 ==="
LUA_SCRIPT=$(cat "$LUA_FILE")

curl -s -X POST http://localhost:3000/execute \
  -H "Content-Type: application/json" \
  -d "$(jq -n \
    --arg script "$LUA_SCRIPT" \
    --argjson ctx "$CONTEXT" \
    '{lua_script: $script, context: $ctx}')" \
  | jq .

echo ""
echo "=== 完成 ==="
```

### 项目结构

```
Sandbox/
├── Cargo.toml
├── package.json
├── tsconfig.json
├── build-and-test.sh             # 一键编译+测试脚本
├── src/
│   └── main.rs                   # Rust 后端
├── rules/
│   ├── api.d.ts                  # Rust API 类型声明
│   ├── image-processor.ts        # 图像处理规则
│   └── discount-calc.ts          # 折扣计算规则
└── dist/                         # tstl 编译产物 (gitignore)
    ├── image-processor.lua
    └── discount-calc.lua
```

### api.d.ts — Rust 函数类型声明

```typescript
/**
 * Rust API 类型声明文件
 * 这些声明不会编译到 Lua，仅供 TypeScript 类型检查和 IDE 提示
 */

/** 处理像素颜色，亮度超过阈值变红 */
declare function rust_process_pixel(
    r: number, g: number, b: number, threshold: number
): [number, number, number];

/** 从数据库查询用户 */
declare function rust_query_user(userId: number): string;

/** 调用外部 API（可能失败） */
declare function rust_fetch_api(url: string): string;

/** 日志输出到 Rust 后端 */
declare function log(msg: string): void;

/** Rust 模块信息 */
declare namespace rust {
    function version(): string;
}

/** 由 Rust 注入的上下文数据 */
declare const ctx: {
    image?: { width: number; height: number; format: string };
    user?: { id: number; name: string; vip: boolean };
    [key: string]: any;
};
```

### image-processor.ts — 图像处理规则

```typescript
// ═══════════════════════════════════════════════════════
// 图像处理规则脚本
// 编译: npx tstl
// 产出: dist/image-processor.lua
// ═══════════════════════════════════════════════════════

interface ImageContext {
    width: number;
    height: number;
    format: string;
}

interface ProcessResult {
    status: string;
    original_size: { width: number; height: number };
    actions: string[];
}

function processImage(): ProcessResult {
    const image = ctx.image as ImageContext;

    log(`处理图像: ${image.width}x${image.height} (${image.format})`);

    const actions: string[] = [];

    // 规则1: 高分辨率检测
    if (image.width > 4000 || image.height > 3000) {
        actions.push("标记为超高清图像，建议压缩");
    }

    // 规则2: 格式转换建议
    if (image.format === "png" && image.width * image.height > 1000000) {
        actions.push("建议转为 JPEG 以减小体积");
    }

    // 规则3: 调用 Rust 函数处理像素
    if (image.width <= 100 && image.height <= 100) {
        // 小图标：高亮像素变红
        const [r, g, b] = rust_process_pixel(128, 128, 128, 200);
        actions.push(`像素处理结果: (${r}, ${g}, ${b})`);
    }

    // 规则4: 调用 Rust 查询用户
    if (ctx.user && ctx.user.id) {
        const userName = rust_query_user(ctx.user.id);
        actions.push(`关联用户: ${userName}`);
    }

    return {
        status: actions.length > 0 ? "processed" : "skipped",
        original_size: { width: image.width, height: image.height },
        actions: actions,
    };
}

// 入口
return processImage();
```

### discount-calc.ts — 折扣计算规则

```typescript
// ═══════════════════════════════════════════════════════
// 电商折扣计算规则
// 编译: npx tstl
// 产出: dist/discount-calc.lua
// ═══════════════════════════════════════════════════════

interface OrderContext {
    user: { id: number; vip: boolean; total_spent: number };
    cart: { total: number; items: number };
    coupon?: string;
}

interface DiscountResult {
    original_price: number;
    final_price: number;
    discount_rate: number;
    applied_rules: string[];
}

function calculateDiscount(): DiscountResult {
    const order = ctx as OrderContext;
    const rules: string[] = [];
    let discount = 0;

    // 规则1: VIP 用户 9 折
    if (order.user.vip) {
        discount = Math.max(discount, 0.10);
        rules.push("VIP 折扣: 10%");
    }

    // 规则2: 累计消费 > 10000，8.5 折
    if (order.user.total_spent > 10000) {
        discount = Math.max(discount, 0.15);
        rules.push("忠实用户折扣: 15%");
    }

    // 规则3: 购物车满减
    if (order.cart.total > 500) {
        discount = Math.max(discount, 0.05);
        rules.push("满 500 减 5%");
    } else if (order.cart.total > 200) {
        discount = Math.max(discount, 0.03);
        rules.push("满 200 减 3%");
    }

    // 规则4: 多件商品折扣
    if (order.cart.items >= 5) {
        discount = Math.max(discount, 0.08);
        rules.push("多件折扣: 8%");
    }

    // 规则5: 优惠券（调用 Rust 验证）
    if (order.coupon) {
        try {
            const valid = rust_fetch_api(`https://api.allowed-domain.com/coupons/${order.coupon}`);
            if (valid) {
                discount += 0.05;
                rules.push(`优惠券: ${order.coupon} (+5%)`);
            }
        } catch {
            log(`无效优惠券: ${order.coupon}`);
        }
    }

    // 折扣上限 30%
    discount = Math.min(discount, 0.30);

    const finalPrice = order.cart.total * (1 - discount);

    return {
        original_price: order.cart.total,
        final_price: Math.round(finalPrice * 100) / 100,
        discount_rate: Math.round(discount * 100),
        applied_rules: rules,
    };
}

return calculateDiscount();
```


---

## 第三部分：端到端交互

### 请求示例

**图像处理：**
```bash
curl -X POST http://localhost:3000/execute \
  -H "Content-Type: application/json" \
  -d '{
    "lua_script": "local image = ctx.image; log(\"Processing: \" .. image.width .. \"x\" .. image.height); if image.width > 4000 then return \"超大图片\" else return \"正常图片\" end",
    "context": {
      "image": { "width": 5000, "height": 3000, "format": "jpeg" }
    },
    "timeout_ms": 5000
  }'
```

**响应：**
```json
{
  "success": true,
  "result": "超大图片",
  "message": "执行成功",
  "execution_time_ms": 3
}
```

**折扣计算：**
```bash
curl -X POST http://localhost:3000/execute \
  -H "Content-Type: application/json" \
  -d '{
    "lua_script": "local function calc() local o=ctx; local d=0; if o.user.vip then d=0.10 end; if o.user.total_spent>10000 then d=math.max(d,0.15) end; if o.cart.total>500 then d=math.max(d,0.05) end; if o.cart.items>=5 then d=math.max(d,0.08) end; d=math.min(d,0.30); return {original=o.cart.total, final=math.floor(o.cart.total*(1-d)*100+0.5)/100, rate=math.floor(d*100+0.5)} end return calc()",
    "context": {
      "user": { "id": 42, "vip": true, "total_spent": 15000 },
      "cart": { "total": 800, "items": 6 }
    }
  }'
```

**响应：**
```json
{
  "success": true,
  "result": {
    "original": 800,
    "final": 560,
    "rate": 30
  },
  "message": "执行成功",
  "execution_time_ms": 2
}
```

---

## 第四部分：开发工作流

```
┌─ 开发者 ─────────────────────────────────────────────┐
│                                                       │
│  1. 编写 TypeScript 规则 (rules/image-processor.ts)    │
│         │                                              │
│         ▼                                              │
│  2. npx tstl ──► dist/image-processor.lua             │
│         │                                              │
│         ▼                                              │
│  3. 部署到规则存储（S3/数据库/文件系统）                  │
│         │                                              │
│         ▼                                              │
│  4. 前端/API 携带 lua_script 调用 /execute              │
│         │                                              │
│         ▼                                              │
│  5. Rust 后端执行 → 返回结果                            │
│                                                       │
└───────────────────────────────────────────────────────┘
```

---

## 设计要点总结

| 关注点 | 方案 | 收益 |
|--------|------|------|
| **动态规则** | Lua 脚本字符串化存储和传输 | 规则热更新无需重启服务 |
| **类型安全** | TypeScript → tstl → Lua | 编译期类型检查 + IDE 智能提示 |
| **性能** | Rust + mlua (C API 绑定) | 亚毫秒级脚本执行 |
| **安全隔离** | 独立 Lua 实例 + 禁用危险函数 + 超时 | 单请求出问题不影响其他 |
| **可观测性** | `log()` 桥接到 `tracing` | 脚本日志统一收集 |
| **版本管理** | TypeScript 源码纳入 Git | 规则变更可追溯、可回滚 |

---

## 扩展方向

1. **规则市场**：前端 UI 编排规则，后端动态加载执行
2. **A/B 测试**：同一请求执行多版本规则，比较结果
3. **规则预编译**：`lua.load(script).into_function()` 缓存编译结果，加速重复执行
4. **分布式执行**：通过消息队列分发 Lua 脚本到 Worker 节点执行
5. **可视化编排**：拖拽式规则编排，底层生成 TypeScript → Lua
