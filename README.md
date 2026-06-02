# Sandbox — 动态工具沙箱 / Dynamic Tool Sandbox

> A secure, fast, embeddable Lua VM sandbox that executes TypeScript-compiled business rules, powered by Rust + mlua + Axum.
>
> 一个安全的、支持动态工具生成的 Lua VM 沙箱。Agent 实时生成 TypeScript 代码，编译为 Lua 后在 Rust 沙箱中执行。

---

## 特性 / Features

| 特性 | Feature | 说明 |
|------|---------|------|
| **动态工具生成** | Dynamic Tool Generation | Agent 实时生成 TypeScript 代码作为工具，编译为 Lua 后执行 |
| **TypeScript → Lua 编译** | TypeScript → Lua Compilation | 用 TypeScript 编写规则，享受类型检查和 IDE 提示 |
| **安全沙箱** | Secure Sandbox | 危险内置函数（`dofile`/`loadfile`/`require`）已禁用，仅暴露白名单 Rust API |
| **热更新** | Hot Reload | 重新编译即可更新规则，无需重启服务 |
| **超快执行** | Ultra-fast Execution | mlua 同步绑定 + tokio 并发，单次执行 < 1ms |
| **Rust API 扩展** | Rust API Extensions | 规则可调用 Rust 提供的像素处理、用户查询、外部 API 等能力 |

---

## 快速开始 / Quick Start

### 启动后端 / Start Backend

```bash
cargo build && cargo run
# 服务启动于 http://localhost:3001
# Server starts at http://localhost:3001
```

### 编写规则 / Write a Rule

在 `rules/` 目录下创建 `.ts` 文件（参考 `rules/discount-calc.ts`）：

```typescript
// Create a .ts file in rules/ (see rules/discount-calc.ts for reference)

interface OrderContext {
    user: { id: number; vip: boolean; total_spent: number };
    cart: { total: number; items: number };
}

function calculateDiscount(): DiscountResult {
    const order = ctx as unknown as OrderContext;
    // ... write your rule logic
}
export = calculateDiscount();
```

### 编译 + 执行 / Build & Execute

```bash
# 默认规则 / Default rule
./build-and-test.sh

# 指定规则和上下文 / Specify rule and context
./build-and-test.sh discount-calc '{"user":{"id":42,"vip":true,"total_spent":15000},"cart":{"total":800,"items":6}}'
./build-and-test.sh image-processor '{"image":{"width":5000,"height":3000,"format":"jpeg"}}'
```

### API 接口 / API Endpoint

```
POST http://localhost:3001/execute
Content-Type: application/json
```

**请求 / Request:**

```json
{
  "lua_script": "local function foo() ... end return foo()",
  "context": { "user": { "id": 1, "vip": true } },
  "timeout_ms": 5000
}
```

**响应 / Response:**

```json
{
  "success": true,
  "result": { ... },
  "message": "执行成功",
  "execution_time_ms": 0
}
```

---

## 项目结构 / Project Structure

```
.
├── Cargo.toml              # Rust 后端依赖 / Rust backend dependencies
├── package.json            # TypeScript + TSTL 依赖 / TypeScript + TSTL dependencies
├── tsconfig.json           # TypeScript 编译配置 / TypeScript compilation config
├── build-and-test.sh       # 编译 + 执行脚本 / Build & execute script
├── rules/                  # TypeScript 规则源码 / TypeScript rule source
│   ├── discount-calc.ts    # 折扣计算规则 / Discount calculation rule
│   ├── image-processor.ts  # 图像处理规则 / Image processing rule
│   └── api.d.ts            # Rust API 类型声明 / Rust API type declarations
├── src/
│   └── main.rs             # Rust 后端（Axum + mlua）/ Rust backend
└── dist/                   # 编译产物（Lua 脚本）/ Compiled output (Lua scripts)
```

---

## Rust API 白名单 / Whitelisted Rust APIs

| 函数 / Function | 说明 / Description |
|----------------|-------------------|
| `log(msg)` | 输出日志到 Rust 端 / Output log to Rust side |
| `rust_process_pixel(r, g, b, threshold)` | 像素处理，返回新颜色 / Pixel processing, returns new color |
| `rust_query_user(userId)` | 从数据库查询用户 / Query user from database |
| `rust_fetch_api(url)` | 调用外部 API（仅允许 allowed-domain.com）/ Call external API (only allowed-domain.com) |
| `rust.version()` | 获取引擎版本 / Get engine version |

---

## 执行流程 / Execution Flow

```
TypeScript (.ts)  →  TSTL 编译 / Compile  →  Lua (.lua)  →  HTTP POST  →  Rust/mlua  →  JSON Response
```

---

## 安全设计 / Security Design

| 层次 / Layer | 机制 / Mechanism | 说明 / Description |
|-------------|------------------|-------------------|
| **模块隔离** / Module Isolation | 禁用 `dofile`/`loadfile`/`require` | 阻止脚本加载外部模块 |
| **超时控制** / Timeout | `tokio::time::timeout` + `spawn_blocking` | 防止死循环耗尽 CPU |
| **API 白名单** / API Whitelist | 只注册允许的 Rust 函数 | 脚本只能调用白名单 API |
| **独立实例** / Isolated Instance | 每次请求新建 `Lua` 实例 | 脚本间完全隔离 |
