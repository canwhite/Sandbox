/**
 * Rust API 类型声明 —— 仅用于 TypeScript 类型检查，不编译到 Lua。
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
