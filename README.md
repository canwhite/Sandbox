# Sandbox
Each request gets an isolated Lua VM with dangerous built-ins (dofile/loadfile/require) nullified and only whitelisted Rust functions exposed, plus per-request    timeouts to prevent resource exhaustion.      
