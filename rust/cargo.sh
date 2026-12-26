#!/bin/sh
# Goi cargo dung cho ca hai worker (CT110 DeepSeek, CT114 Gemini). Vi du: sh rust/cargo.sh test -p astryx-core
D=/srv/ai-workspaces/dsh-home/tools
if [ -x "$D/cargo/bin/cargo" ]; then
  export RUSTUP_HOME="$D/rustup" CARGO_HOME="$D/cargo" PATH="$D/cargo/bin:$PATH"
elif [ -x "$HOME/.cargo/bin/cargo" ]; then
  export PATH="$HOME/.cargo/bin:$PATH"
fi
export CC_x86_64_pc_windows_gnu=gcc AR_x86_64_pc_windows_gnu=ar CARGO_NET_OFFLINE=true
cd "$(dirname "$0")" || exit 1
export CARGO_TARGET_DIR="$PWD/target/$(hostname)"
exec cargo "$@"
