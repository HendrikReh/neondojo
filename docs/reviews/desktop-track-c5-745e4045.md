# Track C5 — Training, Coach, Tutor and Learning Review

**Both clients passed C5 after the native Tutor threshold fix.** The original GPUI run lost the final digit of two edits. The packaged-app follow-up below verified the fix. On 30 November 2026, the Mac mini M4 Pro ran the packaged GPUI app and the production browser build in Chrome at `745e4045` with the C4 refresh fix. Each client started a separate one-point match in Training using the visible setup controls. Both used GNUbg at 1-ply for play and 3-ply for analysis, against an isolated PostgreSQL database.

| Check | Packaged GPUI | Chrome |
| --- | --- | --- |
| Coach feedback | Switched to Coach. Confirming 8/7 8/3 showed a Large Blunder with 0.166 equity loss. Details showed the first attempt and ranked 24/23 13/8 first. | Switched to Coach. Confirming 8/7 8/5 showed a Large Blunder with 0.255 equity loss. Details ranked 8/5 6/5 first. |
| Live Tutor threshold | Selected the contents of the focused field, typed `0.075` and tabbed away. The field and session both held `0.070`. Repeating with `0.085` produced `0.080`. | Set the control to `0.075`, tabbed away and observed **Saved**. The session retained `0.075` through match completion. |
| Learning Review | Opened from the match result. The review showed one first attempt, loss 0.166 and first-attempt PR 83.21. | Returned to the board and opened Learning Review. The review showed one first attempt, loss 0.255 and first-attempt PR 127.5. |

Both drivers continued the original Coach choice and resigned the one-point game to open its review. The saved reviews recorded zero retries and first-attempt losses of 0.166421 and 0.255025 respectively. The browser used a whole-field fill and blur. The GPUI driver sent individual keystrokes and then Tab. Reading the saved session after blur confirmed the original GPUI defect.

## Native Tutor threshold follow-up

On 30 November 2026, the Mac mini M4 Pro ran the rebuilt NeonDojo 1.5.1 release bundle in a fresh one-point Tutor session with private Application Support and isolated PostgreSQL. The editor kept partial input in the field and submitted the full value on Tab or Enter.

| Typed value | Save action | Packaged GPUI field | PostgreSQL session | Session revision |
| --- | --- | --- | --- | --- |
| `0.075` | Tab to leave the field | `0.075` | `0.075` | 2 → 3 |
| `0.085` | Enter, then Tab | `0.085` | `0.085` | 3 → 4 |

For each edit, the driver selected the current value, typed individual characters, and paused before typing the final `5`. PostgreSQL still held the previous value and revision both during that pause and after the last digit, before submission. Each completed edit advanced the revision exactly once. After relaunch, Playing showed `0.085` in the same session at revision 4, still on the same checker turn.
