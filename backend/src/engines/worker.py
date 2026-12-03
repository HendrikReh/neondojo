"""Bundled bounded JSON sidecar. Engine sources and assets remain untouched.

Rust injects the diagnostic probe module as ``integrity`` before calling main;
its RECORD/asset validation is the single shared integrity implementation.
"""
import hashlib
import inspect
import json
import math
import os
import resource
import sys
import time
from itertools import groupby

MAX_REQUEST = 262144
MAX_RESPONSE = 2097152
ADAPTER_VERSION = 1
TOP_TWO_GAP = 0.010
PROBABILITY_EPSILON = 1e-7
# The match equity tables in the supported wheels cover up to 25-away.
MAX_AWAY = 25


def process_cpu_us():
    # RUSAGE_SELF covers every thread of this worker, including the native pool.
    usage = resource.getrusage(resource.RUSAGE_SELF)
    return round((usage.ru_utime + usage.ru_stime) * 1e6)


def validate_profile(plies, threads):
    if type(plies) is not int or not 1 <= plies <= 4 or type(threads) is not int or threads < 2:
        raise ValueError('Unsupported NeonGammon depth or thread count')


def probabilities(values):
    # Native float32 accumulation can exceed exact probability endpoints by
    # ~7.45e-9 (WC2014 game 5 bearoff). Bound rounding below one float32 epsilon;
    # larger errors and inconsistent nesting still fail closed.
    epsilon = PROBABILITY_EPSILON
    if len(values) != 5 or not all(math.isfinite(x) and -epsilon <= x <= 1 + epsilon for x in values):
        raise ValueError('Invalid NeonGammon probabilities')
    w, wg, wb, lg, lb = [min(1.0, max(0.0, x)) for x in values]
    if not (wb <= wg <= w and lb <= lg <= 1 - w + 1e-12):
        raise ValueError('Inconsistent NeonGammon probabilities')
    return [w, wg, wb, 1 - w, lg, lb]


def board(value):
    if not isinstance(value, list) or len(value) != 26 or any(type(x) is not int or abs(x) > 15 for x in value):
        raise ValueError('Invalid Sage board')
    if value[0] < 0 or value[25] < 0:
        raise ValueError('Sage bars must be nonnegative')
    if value[25] + sum(max(0, x) for x in value[1:25]) > 15 or value[0] + sum(max(0, -x) for x in value[1:25]) > 15:
        raise ValueError('Too many checkers')
    return value


def cube_context(request):
    context = request['context']
    away1, away2 = context['away1'], context['away2']
    if max(away1, away2) > MAX_AWAY:
        raise ValueError(f'NeonGammon cannot evaluate {away1}-away vs {away2}-away '
                         f'(supported up to {MAX_AWAY}-away per player)')
    return {key: context[key] for key in ('cube_value', 'cube_owner', 'away1', 'away2', 'is_crawford', 'jacoby')} | {'beaver': False}


def checker_dice(request):
    dice = request['dice']
    if len(dice) != 2 or any(type(x) is not int or not 1 <= x <= 6 for x in dice):
        raise ValueError('Invalid dice')
    return dice


def take_or_beaver_error(result, *, beaver_se_scaled=False):
    # In 4.0.0 a beaver doubles the sampled take equity, but the exposed
    # standard error is still in ordinary double/take units. On 4.1.0+
    # runtime_info()['beaver_se_scaled'] reports that equity_dt_se is
    # already scaled to beaver units.
    error = result.equity_dt_se
    if not result.is_beaver or error is None:
        return error
    return error if beaver_se_scaled else 2 * error


def runtime_info(sage):
    info_fn = getattr(sage, 'runtime_info', None)
    if not callable(info_fn):
        runtime_mod = getattr(sage, 'runtime', None)
        info_fn = getattr(runtime_mod, 'runtime_info', None)
    if callable(info_fn):
        info = info_fn()
        if isinstance(info, dict):
            return info
    return {}


class Runtime:
    def __init__(self, profile, integrity):
        validate_profile(profile['plies'], profile['threads'])
        integrity['deny_network']()
        integrity['validate_platform'](sys.platform == 'darwin' and 'Darwin' or sys.platform,
                                       __import__('platform').machine(), sys.version_info)
        import neongammon
        import bgbot_cpp
        self.sage, self.native, self.integrity = neongammon, bgbot_cpp, integrity
        self.profile = profile
        self.cubeless = profile.get('cubeless', False)
        if type(self.cubeless) is not bool:
            raise ValueError('Invalid NeonGammon cubeless flag')
        self.batch_active = False
        self.legacy_deep = None
        self.policy_analyzers = {}
        self.opponent_policies = {}
        self.identity = self.check_identity()
        self.release = integrity['RELEASES'][self.identity['package_version']]
        if self.release['presets'] and not callable(getattr(self.sage, 'DifficultyPolicy', None)):
            raise ValueError(f"NeonGammon {self.identity['package_version']} did not export DifficultyPolicy")
        if not callable(getattr(self.sage.BgBotAnalyzer, 'cube_decision', None)):
            raise ValueError('NeonGammon did not export BgBotAnalyzer.cube_decision; install the locked wheels')
        expected = profile.get('artifact_fingerprint')
        if expected and expected != self.identity['artifact_fingerprint']:
            raise ValueError('NeonGammon assets changed since submission; restore the saved installation')
        # Cubeless 1-ply evaluates serially; cubeless 2..4-ply runs native
        # multi-ply search with parallel_evaluate=True and searches its
        # filtered top candidates at full depth. Wrap construction and the
        # startup check so both native strategy creation and checker_play
        # report their configured thread budgets.
        def build_and_check():
            self.analyzer = neongammon.BgBotAnalyzer(
                eval_level=f"{profile['plies']}ply", cubeful=not self.cubeless,
                parallel_threads=profile['threads'])
            return self.analyzer.checker_play(list(neongammon.STARTING_BOARD), 3, 1, beaver=False)

        opening, observed = integrity['observe_thread_budgets'](neongammon, build_and_check)
        self.models = None
        self.rollout_models = None
        if self.release['shared_models']:
            self.models = neongammon.BatchModels.from_analyzer(self.analyzer)
        self.policy_analyzers[profile['plies']] = self.analyzer
        serial = (self.cubeless and profile['plies'] == 1) or (
            not self.cubeless and profile['plies'] == 1
            and getattr(neongammon.analyzer, 'SERIAL_CUBEFUL_1PLY', False) is True
        )
        integrity['validate_thread_budget'](profile['threads'], observed, serial=serial)
        if not opening.moves:
            raise ValueError('NeonGammon capability check returned no candidates')
        for move in opening.moves:
            integrity['validate_result'](move, probabilities)
        self.verify()

    def check_identity(self):
        value = self.integrity['identity'](self.sage, self.native)
        try:
            self.integrity['validate_versions'](value)
        except self.integrity['ProbeError']:
            raise ValueError('Unsupported NeonGammon/NumPy version; install the locked wheels') from None
        # Include the RECORD file itself, dependency version, and model selection.
        distribution = __import__('importlib.metadata', fromlist=['distribution']).distribution('neongammon')
        record = distribution.read_text('RECORD')
        if not record:
            raise ValueError('Missing NeonGammon wheel RECORD')
        console_script = self.integrity['RELEASES'][value['neongammon']].get('console_script')
        if console_script:
            # pip generates this launcher with the venv's interpreter path.
            # The sidecar invokes that interpreter directly.
            entry = f'../../../bin/{console_script},'
            record = ''.join(line for line in record.splitlines(keepends=True) if not line.startswith(entry))
        manifest = {k: value[k] for k in ('identity_sha256', 'neongammon', 'numpy', 'production_model', 'strategy')}
        manifest['record_sha256'] = hashlib.sha256(record.encode()).hexdigest()
        return {'package_version': value['neongammon'],
                'artifact_fingerprint': hashlib.sha256(json.dumps(manifest, sort_keys=True).encode()).hexdigest()}

    def verify(self):
        """Complete check: hash every locked file again and record the metadata guarding it."""
        # Record the metadata first: a change made while hashing leaves the
        # record stale, so the next guarded check repeats the complete one.
        paths = self.integrity['locked_paths'](self.sage, self.native)
        snapshot = self.integrity['stat_snapshot'](paths)
        if self.check_identity() != self.identity:
            raise ValueError('NeonGammon installation changed during evaluation')
        self.guard = paths, snapshot

    def verify_unchanged(self):
        """Check installation metadata at request and batch boundaries.

        Unchanged metadata of every locked path, recorded at the last complete
        check, stands for that check; any difference runs the complete check
        immediately, which rejects a changed installation as before.
        """
        guard = getattr(self, 'guard', None)
        if guard is None or self.integrity['stat_snapshot'](guard[0]) != guard[1]:
            self.verify()

    def top_two_candidates(self, before, dice, moves, context):
        if self.release['shared_models']:
            return self.analyzer.top_two_promote(before, moves, max_gap=TOP_TWO_GAP, **context)
        if len(moves) < 2 or self.sage.board.is_race(before):
            return moves, '2-ply'
        if any(move.eval_level != '2-ply' for move in moves[:2]):
            raise ValueError('NeonGammon did not evaluate both leading candidates at 2-ply')
        if moves[0].equity - moves[1].equity > TOP_TWO_GAP:
            return moves, '2-ply'
        # These releases expose a full 3-ply checker search. Keep precisely
        # the original pair and its tie ordering after the deeper search.
        if self.legacy_deep is None:
            self.legacy_deep = self.sage.BgBotAnalyzer(eval_level='3ply', parallel_threads=self.profile['threads'])
        pair = [move.board for move in moves[:2]]
        deep = self.legacy_deep.checker_play(before, *dice, force_boards=pair, **context)
        scored = [move for move in deep.moves if move.board in pair]
        if len(scored) != 2 or any(move.eval_level != '3-ply' for move in scored):
            raise ValueError('NeonGammon omitted a promoted candidate')
        return sorted(scored, key=lambda move: (-move.equity, -move.cubeless_equity, move.board)), '3-ply'

    def policy_analyzer(self, depth):
        if depth not in self.policy_analyzers:
            self.policy_analyzers[depth] = self.sage.BgBotAnalyzer(
                eval_level=f'{depth}ply', models=self.models, parallel_threads=self.profile['threads'])
        return self.policy_analyzers[depth]

    def opponent_policy(self, difficulty, seed):
        if not self.release['presets']:
            raise ValueError('NeonGammon difficulty presets require NeonGammon 3.1.0 or newer')
        if not self.release['shared_models']:
            # Earlier releases expose the deterministic RNG seed only at construction.
            return self.sage.DifficultyPolicy(difficulty, seed=seed, parallel_threads=self.profile['threads'])
        if difficulty not in self.opponent_policies:
            checker_depth = self.profile['plies'] if difficulty == 'full_strength' else 1
            cube_depth = 2 if difficulty == 'full_strength' else 1
            checker_analyzer = self.policy_analyzer(checker_depth)
            cube_analyzer = self.policy_analyzer(cube_depth)
            try:
                params = inspect.signature(self.sage.DifficultyPolicy).parameters
            except (TypeError, ValueError):
                params = ()
            analyzer_kwarg = 'checker_analyzer' if 'checker_analyzer' in params else 'analyzer'
            self.opponent_policies[difficulty] = self.sage.DifficultyPolicy(
                difficulty,
                **{analyzer_kwarg: checker_analyzer},
                cube_analyzer=cube_analyzer,
                seed=seed,
                parallel_threads=self.profile['threads'],
            )
        policy = self.opponent_policies[difficulty]
        policy.reseed(seed)
        return policy

    def checker_input(self, request):
        before = board(request['board'])
        dice = checker_dice(request)
        context = cube_context(request)
        forced = request.get('force_board')
        all_legal = request.get('all_legal', False)
        top_two = request.get('top_two', False)
        if (type(all_legal) is not bool or type(top_two) is not bool
                or sum((all_legal, top_two, forced is not None)) > 1
                or top_two and (self.cubeless or self.profile['plies'] != 2)):
            raise ValueError('Invalid checker candidate scope')
        force_boards = None
        if forced is not None:
            forced = board(forced)
            if forced not in self.sage.possible_moves(before, *dice):
                raise ValueError('Forced played board is not legal')
            force_boards = [forced]
        elif all_legal:
            force_boards = [board(list(move)) for move in self.sage.possible_moves(before, *dice)]
        return dict(board=before, die1=dice[0], die2=dice[1], force_boards=force_boards, **context)

    def checker_output(self, request, native):
        before, dice = request['board'], request['dice']
        forced = request.get('force_board')
        depth = f"{self.profile['plies']}-ply"
        candidates = native.moves
        if request.get('top_two'):
            candidates, depth = self.top_two_candidates(before, dice, candidates, cube_context(request))
        from neongammon.text_export import compute_move_notation
        moves = []
        for move in candidates:
            try:
                self.integrity['validate_result'](move, probabilities)
            except Exception as error:
                raise ValueError(f'Invalid checker evaluation: board={before}, dice={dice}; {error}') from error
            if move.eval_level != depth:
                if not request.get('all_legal') and move.board != forced:
                    continue
                raise ValueError('NeonGammon returned a forced candidate below the requested depth')
            moves.append({'board': board(move.board), 'notation': compute_move_notation(before, move.board, *dice),
                          'equity': move.equity, 'probabilities': probabilities(move.probs.to_list())})
        if not moves or forced is not None and not any(move['board'] == forced for move in moves):
            raise ValueError('NeonGammon omitted the played candidate')
        return moves

    def cube_output(self, result):
        self.integrity['validate_result'](result, probabilities)
        if result.eval_level != f"{self.profile['plies']}-ply":
            raise ValueError('NeonGammon returned a cube evaluation below the requested depth')
        return {'no_double': result.equity_nd, 'take': result.equity_dt, 'pass': result.equity_dp,
                'probabilities': probabilities(result.probs.to_list())}

    def evaluate_batch(self, request):
        checker = request['operation'] == 'checker_batch'
        rows = request['rows']
        if (not self.batch_active or not isinstance(rows, list) or not 1 <= len(rows) <= 64
                or any(row['operation'] != ('checker' if checker else 'cube') for row in rows)):
            raise ValueError('Invalid verified batch rows')
        if not checker and (self.cubeless or any(row.get('decision_only') for row in rows)):
            raise ValueError('Invalid cube evaluation batch')
        inputs = [self.checker_input(row) if checker else dict(board=board(row['board']), **cube_context(row))
                  for row in rows]
        # Older native batches give a heavy double only one thread. The
        # cooperative scheduler in 3.2.1 can distribute its legal moves.
        depth = self.profile['plies']
        scalar = self.analyzer.checker_play if checker else self.analyzer.cube_action
        if checker:
            can_batch = (not self.cubeless and self.release['checker_batch']
                         and (depth < 3 or self.release['deep_checker_batch']))
        else:
            can_batch = self.release['shared_models']
        # The checker API takes Jacoby once per call. Cube inputs carry it per row.
        groups = groupby(inputs, key=lambda row: row['jacoby']) if checker and can_batch else [(False, inputs)]
        native = []
        for jacoby, group in groups:
            group = list(group)
            if not can_batch or len(group) == 1:
                native.extend(scalar(**row) for row in group)
                continue
            if self.models is None:  # 3.1.2 has no from_analyzer constructor.
                self.models = self.sage.BatchModels()
            evaluate = self.sage.batch_checker_play if checker else self.sage.batch_cube_action_nply
            native.extend(evaluate(group, eval_level=f"{depth}ply", jacoby=jacoby, beaver=False,
                                   models=self.models, n_threads=self.profile['threads']))
        return [self.checker_output(row, result) if checker else self.cube_output(result)
                for row, result in zip(rows, native, strict=True)]

    def handle_batch_boundary(self, operation):
        if operation == 'begin_batch':
            if self.batch_active:
                raise ValueError('Integrity batch already active')
            self.verify_unchanged()
            self.batch_active = True
            return self.identity, None
        if not self.batch_active:
            raise ValueError('No active integrity batch')
        self.verify_unchanged()
        self.batch_active = False
        return self.identity, None

    def handle_opponent(self, request):
        before = board(request['board'])
        kwargs = cube_context(request)
        difficulty, seed = request['difficulty'], request['seed']
        # Older Full Strength sessions pin 2-ply for both decisions.
        allowed_plies = (2, 3) if difficulty == 'full_strength' else (1,)
        if (self.cubeless or self.profile['plies'] not in allowed_plies
                or type(seed) is not int or not 0 <= seed < 2**64):
            raise ValueError('Invalid opponent policy request')
        release = getattr(self, 'release', None) or {}
        if request['operation'] == 'opponent_checker':
            dice = checker_dice(request)
            if self.profile['plies'] == 3 and not release.get('shared_models', False):
                if not release.get('presets', False):
                    raise ValueError('NeonGammon difficulty presets require NeonGammon 3.1.0 or newer')
                # Pre-3.2.0 wheels construct a 2-ply DifficultyPolicy without analyzer injection.
                selected = self.analyzer.checker_play(before, *dice, **kwargs).moves[0].board
            else:
                policy = self.opponent_policy(difficulty, seed)
                selected = policy.select_checker_move(before, *dice, **kwargs)
            return board(selected)
        policy = self.opponent_policy(difficulty, seed)
        decision = policy.cube_decision(before, **kwargs)
        return {'should_double': decision.should_double, 'should_take': decision.should_take}

    def handle_checker(self, request):
        return self.checker_output(request, self.analyzer.checker_play(**self.checker_input(request)))

    def handle_resignation(self, request):
        before = board(request['board'])
        kwargs = cube_context(request)
        level = request['level']
        if type(level) is not int or level not in (1, 2, 3):
            raise ValueError('Invalid resignation level')
        dice = request['dice']
        if dice[0] and dice[1]:
            continuation = self.analyzer.checker_play(before, *dice, **kwargs).moves[0].equity
        else:
            # Only the no-double equity matters; skip cube_action's probability search.
            continuation = self.analyzer.cube_decision(before, **kwargs).equity_nd
        # Independent terminal outcome for the offered single/gammon/
        # backgammon. Place gammon checkers on point 7 (outside the 6-point
        # bearoff table) so NeonGammon 4.0.0 evaluates p_gammon_loss as 1.0.
        terminal = [0] * 26
        terminal[25 if level == 3 else (7 if level == 2 else 6)] = 1 if level == 1 else 15
        offered = self.analyzer.post_move_analytics(
            terminal, **{key: value for key, value in kwargs.items() if key != 'beaver'})
        self.integrity['validate_result'](offered, probabilities)
        if not math.isfinite(continuation):
            raise ValueError('Invalid resignation continuation equity')
        return {'accept': offered.cubeful_equity <= continuation + 1e-9,
                'continuation': continuation, 'offered': offered.cubeful_equity}

    def handle_cube(self, request):
        before = board(request['board'])
        kwargs = cube_context(request)
        if self.cubeless:
            raise ValueError('A cubeless NeonGammon profile makes no cube decisions')
        decision_only = request.get('decision_only', False)
        if type(decision_only) is not bool:
            raise ValueError('Invalid cube decision scope')
        if not decision_only:
            return self.cube_output(self.analyzer.cube_action(before, **kwargs))
        # Same equities as cube_action, without its second, cubeless
        # search for probabilities the caller does not use.
        result = self.analyzer.cube_decision(before, **kwargs)
        equities = (result.equity_nd, result.equity_dt, result.equity_dp, result.optimal_equity)
        if not all(math.isfinite(value) for value in equities):
            raise ValueError(f'Invalid cube decision: board={before}, context={kwargs}')
        if result.eval_level != f"{self.profile['plies']}-ply":
            raise ValueError('NeonGammon returned a cube evaluation below the requested depth')
        return {'no_double': result.equity_nd, 'take': result.equity_dt, 'pass': result.equity_dp}

    def rollout(self, request, progress):
        if not self.release.get('rollouts', False):
            raise ValueError(
                f"Rollouts are not supported by NeonGammon {self.identity['package_version']}"
            )
        trials = request['trials']
        depth = request['truncation_plies']
        seed = request['seed']
        checker = request['operation'] == 'rollout_checker'
        plies = request['decision_plies']
        bearoff = request['bearoff_db']
        settings = self.integrity['ROLLOUT_SETTINGS']['checker' if checker else 'cube']
        if (type(plies) is not int or not 1 <= plies <= settings['decision_plies']
                or type(bearoff) is not bool
                or type(trials) is not int or not 36 <= trials <= settings['max_trials']
                or type(depth) is not int or not 0 <= depth <= 24
                or type(seed) is not int or not 0 <= seed <= 2147483647):
            raise ValueError('Invalid fixed rollout settings')
        cubeful = request.get('cube_enabled', True)
        if bearoff:
            models = getattr(self, 'models', None)
            if models is None:
                models = self.sage.BatchModels(bearoff_db=True)
                self.models = models
        else:
            models = getattr(self, 'rollout_models', None)
            if models is None:
                models = self.sage.BatchModels(bearoff_db=False)
                self.rollout_models = models
        analyzer = self.sage.BgBotAnalyzer(
            eval_level='rollout', n_trials=trials, truncation_depth=depth,
            decision_ply=plies, truncation_ply=plies, late_ply=plies, target_se=0.0,
            parallel_threads=self.profile['threads'], seed=seed, models=models,
            prefilter_threshold=0.0, cubeful=cubeful, cubeful_trial_moves=cubeful)
        last = 0
        emitted_at = 0.0

        def callback(done, total, *_partial):
            nonlocal last, emitted_at
            if total != trials or not 0 <= done <= total:
                raise ValueError('Unexpected NeonGammon rollout trial count')
            now = time.monotonic()
            if done > last and (now - emitted_at >= 0.4 or done == total):
                progress(done, total)
                emitted_at = now
            last = max(last, done)

        kwargs = cube_context(request)
        # With doubling disabled the cap is inert. NeonGammon accepts 0 (default) or a cap >= 2.
        kwargs.update(beaver=request.get('beaver', False), max_cube_value=request['max_cube_value'] if cubeful else 0,
                      progress_callback=callback)
        may_beaver = (cubeful and kwargs['beaver'] and kwargs['away1'] == 0
                      and (kwargs['max_cube_value'] == 0
                           or 4 * kwargs['cube_value'] <= kwargs['max_cube_value']))
        beaver_se_scaled = bool(runtime_info(self.sage).get('beaver_se_scaled', False))
        before = board(request['board'])
        terminal = checker and not any(x > 0 for x in before[1:])
        # On 4.0.0 post_move_analytics rolls out the opponent's optimal cube
        # action without scaling beaver SE or identifying the action. Request
        # the pre-roll decision directly unless runtime_info reports scaled SE.
        opponent_cube = (not beaver_se_scaled and checker and not terminal and cubeful
                         and may_beaver and kwargs['cube_owner'] != 'player')
        if opponent_cube:
            kwargs['cube_owner'] = 'player' if kwargs['cube_owner'] == 'opponent' else 'centered'
            result = analyzer.cube_action(self.sage.flip_board(before), **kwargs)
            equities = [-result.optimal_equity]
            error = result.equity_nd_se
            if result.should_double:
                error = (take_or_beaver_error(result, beaver_se_scaled=beaver_se_scaled)
                         if result.should_take else 0.0)
            errors = [error]
        elif checker:
            result = analyzer.post_move_analytics(before, **kwargs)
            equities = [result.cubeful_equity if cubeful else result.cubeless_equity]
            errors = [result.cubeful_se if cubeful else result.cubeless_se]
        else:
            result = analyzer.cube_action(before, **kwargs)
            equities = [result.equity_nd, result.equity_dt, result.equity_dp]
            errors = [result.equity_nd_se, result.equity_dt_se, None]
            if result.is_beaver:
                if not may_beaver or kwargs['cube_owner'] == 'opponent' or result.equity_dt >= 0:
                    raise ValueError('Unexpected NeonGammon beaver context')
                unbeavered = getattr(result, 'equity_dt_unbeavered', None)
                equities[1] = unbeavered if unbeavered is not None else result.equity_dt / 2
                equities.append(result.equity_dt)
                unbeavered_se = getattr(result, 'equity_dt_unbeavered_se', None)
                if unbeavered_se is not None:
                    errors[1] = unbeavered_se
                elif beaver_se_scaled and errors[1] is not None:
                    errors[1] = result.equity_dt_se / 2
                errors.append(take_or_beaver_error(result, beaver_se_scaled=beaver_se_scaled))
        if (last != trials and not (terminal and last == 0)) or result.eval_level != 'Rollout':
            raise ValueError('NeonGammon did not complete the requested rollout')
        if not all(math.isfinite(x) for x in equities) or not all(
                x is None or math.isfinite(x) and x >= 0 for x in errors):
            raise ValueError('Invalid rollout equity or standard error')
        outcomes = probabilities(result.probs.to_list())
        if opponent_cube:
            outcomes = outcomes[3:] + outcomes[:3]
        return {'equities': equities, 'errors': errors, 'trials': last, 'probabilities': outcomes}

    def probe_rollouts(self):
        start = list(self.sage.STARTING_BOARD)
        check = {'trials': 36, 'truncation_plies': 2, 'seed': 17, 'max_cube_value': 1024,
                 'context': {'away1': 5, 'away2': 3, 'is_crawford': False, 'jacoby': False,
                             'cube_value': 1, 'cube_owner': 'centered'}}
        capabilities = {}
        for subject in ('checker', 'cube'):
            try:
                before = list(self.sage.possible_moves(start, 3, 1)[0]) if subject == 'checker' else start
                settings = self.integrity['ROLLOUT_SETTINGS'][subject]
                request = dict(check, operation='rollout_' + subject, board=before,
                               decision_plies=settings['decision_plies'],
                               bearoff_db=settings['bearoff_db'])
                output, observed = self.integrity['observe_thread_budgets'](
                    self.sage, lambda req=request: self.rollout(req, lambda *_: None))
                self.integrity['validate_thread_budget'](self.profile['threads'], observed)
                capabilities[subject] = output['errors'][0] is not None
            except Exception:
                capabilities[subject] = False
        return capabilities

    def dispatch(self, request, progress=None):
        operation = request['operation']
        if operation in ('begin_batch', 'end_batch'):
            return self.handle_batch_boundary(operation)
        if self.batch_active and operation not in ('checker', 'cube', 'checker_batch', 'cube_batch_nply'):
            raise ValueError('Unsupported integrity batch operation')
        if not self.batch_active:
            self.verify_unchanged()
        handlers = {
            'checker_batch': self.evaluate_batch,
            'cube_batch_nply': self.evaluate_batch,
            'identity': lambda _: self.identity,
            'probe_rollouts': lambda _: self.probe_rollouts(),
            'rollout_checker': lambda row: self.rollout(row, progress),
            'rollout_cube': lambda row: self.rollout(row, progress),
            'opponent_checker': self.handle_opponent,
            'opponent_cube': self.handle_opponent,
            'checker': self.handle_checker,
            'resignation': self.handle_resignation,
            'cube': self.handle_cube,
        }
        handler = handlers.get(operation)
        if handler is None:
            raise ValueError('Unsupported sidecar operation')
        # Engine work only: integrity checks before and after stay outside.
        cpu_before, wall_before = process_cpu_us(), time.perf_counter_ns()
        result = handler(request)
        cost = {'cpu_us': process_cpu_us() - cpu_before,
                'wall_us': (time.perf_counter_ns() - wall_before) // 1000}
        if not self.batch_active:
            self.verify_unchanged()
        return result, cost


def main(integrity):
    # Isolate native stdout chatter from the JSON transport, including C printf.
    protocol = os.fdopen(os.dup(1), 'w', buffering=1)
    os.dup2(2, 1)
    runtime = None
    while True:
        line = sys.stdin.buffer.readline(MAX_REQUEST + 1)
        if not line:
            return
        request_id = None
        try:
            if len(line) > MAX_REQUEST or not line.endswith(b'\n'):
                raise ValueError('Sidecar request exceeded its bound')
            request = json.loads(line)
            request_id = request['id']
            if type(request_id) is not int or request_id < 1:
                raise ValueError('Invalid request ID')
            if runtime is None:
                if request['operation'] != 'initialize':
                    raise ValueError('Sidecar handshake required')
                runtime = Runtime(request['profile'], integrity)
                result, cost = runtime.identity, None
            else:
                def progress(done, total):
                    protocol.write(json.dumps({'id': request_id, 'progress': done, 'total': total}) + '\n')
                result, cost = runtime.dispatch(request, progress)
            envelope = {'id': request_id, 'result': result}
            if cost is not None:
                envelope['cost'] = cost
            response = json.dumps(envelope, allow_nan=False, separators=(',', ':'))
            if len(response.encode()) + 1 > MAX_RESPONSE:
                if request['operation'] in ('checker_batch', 'cube_batch_nply') and len(request['rows']) > 1:
                    response = json.dumps({'id': request_id, 'result': {'split': True}})
                else:
                    raise ValueError('Sidecar output exceeded its bound')
            protocol.write(response + '\n')
        except Exception as error:
            # Fail closed: Rust discards the process after every error.
            protocol.write(json.dumps({'id': request_id, 'error': str(error)[:2000]}, allow_nan=False) + '\n')
            return
