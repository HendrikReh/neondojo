// SPDX-License-Identifier: MPL-2.0
// Thin C ABI bridge to NeonGammon v6.0.0's Stage 13 (DCFN v6.3) DirectCubefulEngine.

#include "bgbot/direct_cubeful.h"

#include <algorithm>
#include <atomic>
#include <cstdint>
#include <cstdio>
#include <cstring>
#include <exception>
#include <string>
#include <vector>

using namespace bgbot;

namespace {

void write_error(char* err_buf, size_t err_len, const char* msg) {
    if (!err_buf || err_len == 0) return;
    if (!msg) msg = "unknown C++ error";
    const size_t n = std::min(err_len - 1, std::strlen(msg));
    std::memcpy(err_buf, msg, n);
    err_buf[n] = '\0';
}

struct NgCubeInfo {
    int32_t cube_value;
    int32_t owner; // 0 = centered, 1 = player, 2 = opponent
    int32_t away1;
    int32_t away2;
    uint8_t is_crawford;
    uint8_t jacoby;
    uint8_t beaver;
    uint8_t gammonless; // 0 = Off, 1 = Fitted
    int32_t max_cube_value;
};

struct NgMoveEval {
    int32_t board[26];
    float equity;
    float equity_diff;
    float cubeless_equity;
    float probs[5];
    int16_t eval_ply;
    uint8_t has_cubeless;
    uint8_t _pad;
};

struct NgCubeDecision {
    float equity_nd;
    float equity_dt;
    float equity_dp;
    float optimal_equity;
    float equity_nd_se;
    float equity_dt_se;
    float equity_dt_unbeavered;
    float equity_dt_unbeavered_se;
    float equity_double_gap_se;
    float probs[5];
    float cubeless_equity;
    uint8_t should_double;
    uint8_t should_take;
    uint8_t is_beaver;
    uint8_t has_cubeless;
    uint8_t cancelled;
    uint8_t _pad[3];
};

Board to_board(const int32_t* raw) {
    Board b{};
    for (int i = 0; i < 26; ++i) b[i] = raw[i];
    return b;
}

CubeInfo to_cube_info(const NgCubeInfo& in) {
    CubeInfo ci{};
    ci.cube_value = in.cube_value;
    ci.owner = (in.owner == 1) ? CubeOwner::PLAYER
             : (in.owner == 2) ? CubeOwner::OPPONENT
                               : CubeOwner::CENTERED;
    ci.match = MatchInfo{in.away1, in.away2, in.is_crawford != 0};
    const bool is_match = (in.away1 > 0 || in.away2 > 0);
    ci.jacoby = is_match ? false : (in.jacoby != 0);
    ci.beaver = is_match ? false : (in.beaver != 0);
    ci.max_cube_value = in.max_cube_value;
    if (in.gammonless != 0 && !is_match && !ci.match.is_crawford) {
        ci.gammonless = Gammonless::Fitted;
        ci.jacoby = false;
    }
    return ci;
}

void fill_move_eval(const DirectMoveEval& src, NgMoveEval& dst) {
    for (int i = 0; i < 26; ++i) dst.board[i] = src.board[i];
    dst.equity = src.equity;
    dst.equity_diff = src.equity_diff;
    dst.cubeless_equity = src.cubeless_equity;
    for (int i = 0; i < 5; ++i) dst.probs[i] = src.probs[i];
    dst.eval_ply = src.eval_ply;
    dst.has_cubeless = src.has_cubeless ? 1 : 0;
    dst._pad = 0;
}

void fill_cube_decision(const DirectCubeDecision& src, NgCubeDecision& dst, bool cancelled) {
    dst.equity_nd = src.equity_nd;
    dst.equity_dt = src.equity_dt;
    dst.equity_dp = src.equity_dp;
    dst.optimal_equity = src.optimal_equity;
    dst.equity_nd_se = src.equity_nd_se;
    dst.equity_dt_se = src.equity_dt_se;
    dst.equity_dt_unbeavered = src.equity_dt;
    dst.equity_dt_unbeavered_se = src.equity_dt_se;
    dst.equity_double_gap_se = src.equity_double_gap_se;
    for (int i = 0; i < 5; ++i) dst.probs[i] = src.probs[i];
    dst.cubeless_equity = src.cubeless_equity;
    dst.should_double = src.should_double ? 1 : 0;
    dst.should_take = src.should_take ? 1 : 0;
    dst.is_beaver = src.is_beaver ? 1 : 0;
    dst.has_cubeless = src.has_cubeless ? 1 : 0;
    dst.cancelled = cancelled ? 1 : 0;
    dst._pad[0] = dst._pad[1] = dst._pad[2] = 0;
}

} // namespace

extern "C" {

struct NgS13Engine {
    DirectCubefulEngine engine;
};

const char* ng_s13_simd_backend() {
    return dcfn_v6::simd_backend_name();
}

NgS13Engine* ng_s13_load(const char* dcfn_path, char* err_buf, size_t err_len) {
    try {
        if (!dcfn_path) {
            write_error(err_buf, err_len, "null dcfn_path");
            return nullptr;
        }
        auto* handle = new NgS13Engine();
        handle->engine.load("", "", std::string(dcfn_path));
        return handle;
    } catch (const std::exception& e) {
        write_error(err_buf, err_len, e.what());
        return nullptr;
    } catch (...) {
        write_error(err_buf, err_len, "unknown exception loading DCFN model");
        return nullptr;
    }
}

void ng_s13_free(NgS13Engine* handle) {
    delete handle;
}

void ng_s13_cancel(const NgS13Engine* handle) {
    if (handle) handle->engine.cancel();
}

void ng_s13_reset_cancel(const NgS13Engine* handle) {
    if (handle) handle->engine.reset_cancel();
}

int32_t ng_s13_checker_play(
    const NgS13Engine* handle,
    const int32_t* board_raw,
    int32_t die1,
    int32_t die2,
    const NgCubeInfo* ci_raw,
    int32_t n_plies,
    int32_t filter_max_moves,
    float filter_threshold,
    const int32_t* force_boards_raw,
    size_t n_force,
    int32_t n_threads,
    NgMoveEval* out_buf,
    size_t out_cap,
    size_t* out_count,
    char* err_buf,
    size_t err_len)
{
    try {
        if (!handle || !board_raw || !ci_raw || !out_count) {
            write_error(err_buf, err_len, "null pointer argument");
            return -1;
        }
        const Board b = to_board(board_raw);
        const CubeInfo ci = to_cube_info(*ci_raw);
        std::vector<Board> forced;
        if (force_boards_raw && n_force > 0) {
            forced.reserve(n_force);
            for (size_t i = 0; i < n_force; ++i) {
                forced.push_back(to_board(force_boards_raw + i * 26));
            }
        }
        std::vector<DirectMoveEval> moves;
        if (n_plies <= 1) {
            moves = handle->engine.analyze_checker_1ply(b, die1, die2, ci, true);
        } else {
            moves = handle->engine.analyze_checker_nply(
                b, die1, die2, ci, n_plies, filter_max_moves, filter_threshold, true,
                forced.empty() ? nullptr : &forced, n_threads);
            // DirectCubefulEngine::evaluate_checker_nply short-circuits single-legal
            // positions (forced move or pass) at 1-ply; score the single post-move
            // board at the requested ply so forced moves report full depth.
            if (moves.size() == 1 && moves[0].eval_ply != static_cast<int16_t>(n_plies)) {
                const Board opp_b = flip(moves[0].board);
                const CubeInfo opp_ci = flip_cube_perspective(ci);
                const DirectCubeDecision cd =
                    handle->engine.analyze_cube_nply(opp_b, opp_ci, n_plies, true, n_threads);
                moves[0].eval_ply = static_cast<int16_t>(n_plies);
                moves[0].equity = -cd.optimal_equity;
                moves[0].equity_diff = 0.0f;
                if (cd.has_cubeless) {
                    const auto mv_p = dcfn_detail::flip_cubeless_probs(cd.probs);
                    moves[0].has_cubeless = true;
                    moves[0].probs = mv_p;
                    moves[0].cubeless_equity = dcfn_detail::cubeless_equity_from_probs(mv_p, ci);
                }
            }
        }
        *out_count = moves.size();
        if (!out_buf || out_cap < moves.size()) {
            return 1; // caller should resize and retry
        }
        for (size_t i = 0; i < moves.size(); ++i) {
            fill_move_eval(moves[i], out_buf[i]);
        }
        return 0;
    } catch (const std::exception& e) {
        write_error(err_buf, err_len, e.what());
        return -1;
    } catch (...) {
        write_error(err_buf, err_len, "unknown exception in checker_play");
        return -1;
    }
}

int32_t ng_s13_score_endpoints(
    const NgS13Engine* handle,
    const int32_t* endpoints_raw,
    size_t n_endpoints,
    const NgCubeInfo* ci_raw,
    int32_t n_plies,
    int32_t n_threads,
    NgMoveEval* out_buf,
    char* err_buf,
    size_t err_len)
{
    try {
        if (!handle || !endpoints_raw || !ci_raw || !out_buf) {
            write_error(err_buf, err_len, "null pointer argument");
            return -1;
        }
        const CubeInfo ci = to_cube_info(*ci_raw);
        const CubeInfo opp_ci = flip_cube_perspective(ci);
        std::vector<DirectMoveEval> moves(n_endpoints);
        for (size_t i = 0; i < n_endpoints; ++i) {
            const Board b = to_board(endpoints_raw + i * 26);
            const Board opp_b = flip(b);
            const DirectCubeDecision cd = (n_plies <= 1)
                ? handle->engine.evaluate_cube_1ply(opp_b, opp_ci, true)
                : handle->engine.analyze_cube_nply(opp_b, opp_ci, n_plies, true, n_threads);
            moves[i].board = b;
            moves[i].eval_ply = static_cast<int16_t>(n_plies);
            moves[i].equity = -cd.optimal_equity;
            if (cd.has_cubeless) {
                const auto mv_p = dcfn_detail::flip_cubeless_probs(cd.probs);
                moves[i].has_cubeless = true;
                moves[i].probs = mv_p;
                moves[i].cubeless_equity = dcfn_detail::cubeless_equity_from_probs(mv_p, ci);
            }
        }
        std::sort(moves.begin(), moves.end(), [](const DirectMoveEval& a, const DirectMoveEval& b) {
            if (a.equity != b.equity) return a.equity > b.equity;
            return a.board < b.board;
        });
        const float best_eq = moves.empty() ? 0.0f : moves[0].equity;
        for (size_t i = 0; i < n_endpoints; ++i) {
            moves[i].equity_diff = moves[i].equity - best_eq;
            fill_move_eval(moves[i], out_buf[i]);
        }
        return 0;
    } catch (const std::exception& e) {
        write_error(err_buf, err_len, e.what());
        return -1;
    } catch (...) {
        write_error(err_buf, err_len, "unknown exception in score_endpoints");
        return -1;
    }
}

int32_t ng_s13_cube_action(
    const NgS13Engine* handle,
    const int32_t* board_raw,
    const NgCubeInfo* ci_raw,
    int32_t n_plies,
    int32_t n_threads,
    NgCubeDecision* out_dec,
    char* err_buf,
    size_t err_len)
{
    try {
        if (!handle || !board_raw || !ci_raw || !out_dec) {
            write_error(err_buf, err_len, "null pointer argument");
            return -1;
        }
        const Board b = to_board(board_raw);
        const CubeInfo ci = to_cube_info(*ci_raw);
        const DirectCubeDecision cd = (n_plies <= 1)
            ? handle->engine.evaluate_cube_1ply(b, ci, true)
            : handle->engine.analyze_cube_nply(b, ci, n_plies, true, n_threads);
        fill_cube_decision(cd, *out_dec, false);
        return 0;
    } catch (const std::exception& e) {
        write_error(err_buf, err_len, e.what());
        return -1;
    } catch (...) {
        write_error(err_buf, err_len, "unknown exception in cube_action");
        return -1;
    }
}

using NgProgressFn = void (*)(int32_t completed, int32_t total, void* user_data);

int32_t ng_s13_rollout_cube(
    const NgS13Engine* handle,
    const int32_t* board_raw,
    const NgCubeInfo* ci_raw,
    int32_t n_trials,
    int32_t trunc_depth,
    int32_t dec_ply,
    int32_t late_ply,
    int32_t late_thresh,
    int32_t leaf_ply,
    int32_t cube_ply,
    int32_t cube_late_ply,
    uint32_t seed,
    int32_t n_threads,
    NgProgressFn progress_cb,
    void* progress_ctx,
    NgCubeDecision* out_dec,
    char* err_buf,
    size_t err_len)
{
    try {
        if (!handle || !board_raw || !ci_raw || !out_dec) {
            write_error(err_buf, err_len, "null pointer argument");
            return -1;
        }
        const Board b = to_board(board_raw);
        const CubeInfo ci = to_cube_info(*ci_raw);
        DirectCubefulEngine::RolloutHooks hooks;
        if (progress_cb) {
            hooks.progress = [progress_cb, progress_ctx](int completed, int total) {
                progress_cb(completed, total, progress_ctx);
            };
        }
        const DirectCubeDecision cd = handle->engine.analyze_cube_rollout(
            b, ci,
            /*level=*/0,
            /*trials=*/n_trials,
            seed,
            n_threads,
            /*depth=*/trunc_depth,
            /*decision=*/dec_ply,
            /*late=*/late_ply,
            /*threshold=*/late_thresh,
            /*leaf=*/leaf_ply,
            /*cube=*/cube_ply,
            /*cube_late=*/cube_late_ply,
            progress_cb ? &hooks : nullptr);
        const bool cancelled = handle->engine.is_cancelled();
        fill_cube_decision(cd, *out_dec, cancelled);
        if (!cancelled && cd.is_beaver && ci.is_money()) {
            if (ci.max_cube_value == 0 && cd.equity_dt > -2.0f) {
                out_dec->equity_dt_unbeavered = 0.5f * cd.equity_dt;
                out_dec->equity_dt_unbeavered_se = 0.5f * cd.equity_dt_se;
            } else {
                // Dropped beaver (-2.0) or capped beaver: recover exact unbeavered
                // Double/Take equity and SE on the same seed.
                CubeInfo no_beaver = ci;
                no_beaver.beaver = false;
                const DirectCubeDecision plain = handle->engine.analyze_cube_rollout(
                    b, no_beaver,
                    /*level=*/0,
                    /*trials=*/n_trials,
                    seed,
                    n_threads,
                    /*depth=*/trunc_depth,
                    /*decision=*/dec_ply,
                    /*late=*/late_ply,
                    /*threshold=*/late_thresh,
                    /*leaf=*/leaf_ply,
                    /*cube=*/cube_ply,
                    /*cube_late=*/cube_late_ply,
                    nullptr);
                if (handle->engine.is_cancelled()) {
                    out_dec->cancelled = 1;
                } else {
                    out_dec->equity_dt_unbeavered = plain.equity_dt;
                    out_dec->equity_dt_unbeavered_se = plain.equity_dt_se;
                }
            }
        }
        return 0;
    } catch (const std::exception& e) {
        write_error(err_buf, err_len, e.what());
        return -1;
    } catch (...) {
        write_error(err_buf, err_len, "unknown exception in rollout_cube");
        return -1;
    }
}

} // extern "C"
