// ═══════════════════════════════════════════════════════════
// 图像处理规则
// 编译: npx tstl  → dist/image-processor.lua
// ═══════════════════════════════════════════════════════════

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

    // 规则2: PNG 大图转 JPEG
    if (image.format === "png" && image.width * image.height > 1_000_000) {
        actions.push("建议转为 JPEG 以减小体积");
    }

    // 规则3: 小图标像素处理
    if (image.width <= 100 && image.height <= 100) {
        const [r, g, b] = rust_process_pixel(128, 128, 128, 200);
        actions.push(`像素处理: (${r}, ${g}, ${b})`);
    }

    // 规则4: 关联用户
    if (ctx.user && ctx.user.id) {
        const userName = rust_query_user(ctx.user.id);
        actions.push(`关联用户: ${userName}`);
    }

    return {
        status: actions.length > 0 ? "processed" : "skipped",
        original_size: { width: image.width, height: image.height },
        actions,
    };
}

export = processImage();
