// SPDX-License-Identifier: MPL-2.0
// Reference dumper for NeonGammon 4.1.0's stratified rollout dice
// (`cpp/src/rollout_dice.cpp`: `PerArray::init`, `generate_stratified_dice`),
// built against libc++ like the wheel. Original work Copyright (C) 2026 Mark Higgins.
//
//   clang++ -std=c++17 -O2 -o dice_reference tools/neongammon-rs/dice_reference.cpp
//   ./dice_reference <n_trials> <max_moves> <seed>
//
// Prints one line per trial: the dice of each half-move as two digits.
#include <algorithm>
#include <cstdint>
#include <cstdio>
#include <cstdlib>
#include <random>
#include <utility>

struct PerArray {
    uint8_t perm[6][128][36];
    void init(uint32_t s) {
        std::mt19937 rng(s);
        for (int i = 0; i < 6; ++i)
            for (int j = i; j < 128; ++j) {
                for (uint8_t k = 0; k < 36; ++k) perm[i][j][k] = k;
                for (int k = 0; k < 35; ++k) {
                    int r = rng() % (36 - k);
                    std::swap(perm[i][j][k], perm[i][j][k + r]);
                }
            }
    }
};
static PerArray pa;

int main(int argc, char** argv) {
    if (argc != 4) return 2;
    const int n = std::atoi(argv[1]), mm = std::atoi(argv[2]);
    const uint32_t seed = static_cast<uint32_t>(std::strtoul(argv[3], nullptr, 10));
    pa.init(seed);
    for (int t = 0; t < n; ++t) {
        std::mt19937 trial_rng(seed + static_cast<uint32_t>(t) * 1000003u + 7u);
        std::uniform_int_distribution<int> die(1, 6);
        for (int m = 0; m < mm; ++m) {
            int a, b;
            if (m < 128) {
                unsigned j = 0, k = 1;
                const int ml = std::min(5, m);
                for (int i = 0; i <= ml; ++i) {
                    j = pa.perm[i][m][((t / k) + j) % 36];
                    k *= 36;
                }
                a = j / 6 + 1;
                b = j % 6 + 1;
            } else {
                a = die(trial_rng);
                b = die(trial_rng);
            }
            std::printf("%d%d", a, b);
        }
        std::printf("\n");
    }
}
