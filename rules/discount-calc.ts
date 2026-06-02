// ═══════════════════════════════════════════════════════════
// 电商折扣计算规则
// 编译: npx tstl  → dist/discount-calc.lua
// ═══════════════════════════════════════════════════════════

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
    const order = ctx as unknown as OrderContext;
    const rules: string[] = [];
    let discount = 0;

    // 规则1: VIP 折扣
    if (order.user.vip) {
        discount = Math.max(discount, 0.10);
        rules.push("VIP 折扣: 10%");
    }

    // 规则2: 忠实用户
    if (order.user.total_spent > 10000) {
        discount = Math.max(discount, 0.15);
        rules.push("忠实用户折扣: 15%");
    }

    // 规则3: 满减
    if (order.cart.total > 500) {
        discount = Math.max(discount, 0.05);
        rules.push("满500减5%");
    } else if (order.cart.total > 200) {
        discount = Math.max(discount, 0.03);
        rules.push("满200减3%");
    }

    // 规则4: 多件折扣
    if (order.cart.items >= 5) {
        discount = Math.max(discount, 0.08);
        rules.push("多件折扣: 8%");
    }

    // 规则5: 优惠券
    if (order.coupon) {
        try {
            rust_fetch_api(`https://api.allowed-domain.com/coupons/${order.coupon}`);
            discount += 0.05;
            rules.push(`优惠券: ${order.coupon} (+5%)`);
        } catch {
            log(`无效优惠券: ${order.coupon}`);
        }
    }

    // 折扣除上限 30%
    discount = Math.min(discount, 0.30);
    const finalPrice = order.cart.total * (1 - discount);

    return {
        original_price: order.cart.total,
        final_price: Math.round(finalPrice * 100) / 100,
        discount_rate: Math.round(discount * 100),
        applied_rules: rules,
    };
}

export = calculateDiscount();
