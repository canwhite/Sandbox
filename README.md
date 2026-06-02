# Sandbox — 动态工具沙箱 / Dynamic Tool Sandbox

> 一个安全的、支持动态工具生成的 Lua VM 沙箱。Agent 实时生成 TypeScript 代码，编译为 Lua 后在 Rust 沙箱中执行。Powered by Rust + mlua + Axum.

---

## 特性 / Features

- **动态工具生成** — Agent 实时生成 TypeScript 代码作为工具，编译为 Lua 后执行
- **TypeScript → Lua 编译** — 用 TypeScript 编写规则，享受类型检查和 IDE 提示
- **安全沙箱** — 危险内置函数（`dofile`/`loadfile`/`require`）已禁用，仅暴露白名单 Rust API
- **热更新** — 重新编译即可更新规则，无需重启服务
- **超快执行** — mlua 同步绑定 + tokio 并发，单次执行 < 1ms
- **Rust API 扩展** — 规则可调用 Rust 提供的像素处理、用户查询、外部 API 等能力

---

## 快速开始 / Quick Start

### 启动后端 / Start Backend

```bash
cargo build && cargo run
# 服务启动于 http://localhost:3001
```

### 编写规则 / Write a Rule

在 `rules/` 目录下创建 `.ts` 文件（参考 `rules/discount-calc.ts`）：

```typescript
interface OrderContext {
    user: { id: number; vip: boolean; total_spent: number };
    cart: { total: number; items: number };
}

function calculateDiscount(): DiscountResult {
    const order = ctx as OrderContext;
    // ...
}
export = calculateDiscount();
```

### 编译 + 执行 / Build & Execute

```bash
# 默认规则
./build-and-test.sh

# 指定规则和上下文
./build-and-test.sh discount-calc '{"user":{"id":42,"vip":true,"total_spent":15000},"cart":{"total":800,"items":6}}'
./build-and-test.sh image-processor '{"image":{"width":5000,"height":3000,"format":"jpeg"}}'
```

### API 接口 / API Endpoint

```
POST http://localhost:3001/execute
Content-Type: application/json

{
  "lua_script": "local function foo() ... end return foo()",
  "context": { "user": { "id": 1, "vip": true } },
  "timeout_ms": 5000
}
```

---

## 项目结构 / Project Structure

```
.
├── Cargo.toml          # Rust 后端依赖
├── package.json        # TypeScript + TSTL 依赖
├── tsconfig.json       # TypeScript 编译配置
├── build-and-test.sh   # 编译 + 执行脚本
├── rules/              # TypeScript 规则源码
│   ├── discount-calc.ts
│   ├── image-processor.ts
│   └── api.d.ts        # Rust API 类型声明
├── src/
│   └── main.rs         # Rust 后端（Axum + mlua）
└── dist/               # 编译产物（Lua 脚本）
```

---

## Rust API 白名单 / Whitelisted Rust APIs

| 函数 | 说明 |
|------|------|
| `log(msg)` | 输出日志到 Rust 端 |
| `rust_process_pixel(r, g, b, threshold)` | 像素处理，返回新颜色 |
| `rust_query_user(userId)` | 从数据库查询用户 |
| `rust_fetch_api(url)` | 调用外部 API（仅允许 allowed-domain.com） |
| `rust.version()` | 获取引擎版本 |

---

## 执行流程 / Execution Flow

```
TypeScript (.ts)  →  TSTL 编译  →  Lua (.lua)  →  HTTP POST  →  Rust/mlua  →  JSON Response
```
