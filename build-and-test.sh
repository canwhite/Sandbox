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
if [ -n "$2" ]; then
    CONTEXT="$2"
else
    CONTEXT='{"user":{"id":42,"vip":true,"total_spent":15000},"cart":{"total":800,"items":6}}'
fi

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
TMP_REQ=$(mktemp)
jq -n \
  --arg script "$(cat "$LUA_FILE")" \
  --argjson ctx "$CONTEXT" \
  '{lua_script: $script, context: $ctx}' > "$TMP_REQ"

curl -s -X POST http://localhost:3001/execute \
  -H "Content-Type: application/json" \
  -d @"$TMP_REQ" | jq .

rm -f "$TMP_REQ"

echo ""
echo "=== 完成 ==="
