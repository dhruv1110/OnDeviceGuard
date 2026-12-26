#!/bin/sh
set -eu
llama=${LLAMA_PREFIX:-/opt/homebrew/opt/llama.cpp}
ggml=${GGML_PREFIX:-/opt/homebrew/opt/ggml}
mkdir -p .local/bench
"${CXX:-c++}" -O2 -std=c++17 -Wall -Wextra -Werror -I"$llama/include" -I"$ggml/include" \
    tools/bench/llama_score.cpp -L"$llama/lib" -Wl,-rpath,"$llama/lib" -lllama -o .local/bench/llama_score
