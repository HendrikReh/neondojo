# Track C4 — Cross-client backup and restore

**Both restore directions recovered the saved data. Both clients showed refresh friction when the other client performed the restore.** The 30 November 2026 check used the packaged GPUI app and production browser build at `fcede8b0` on the Mac mini M4 Pro. Both connected to the same isolated PostgreSQL database.

A dedicated collection named **C4 Original** existed when each client exported its backup. Before each restore, the driver renamed that same collection **C4 Changed** through the application API and verified the changed name in Match database. Both clients checked the incoming archive and displayed a replacement preview before restoring. Renaming the collection preserved the match count, so the collection ID and name provided a separate check on the recovered data.

| Archive source | Restoring client | Result in restoring client | Result in other open client |
| --- | --- | --- | --- |
| Browser download, 24,140,245 bytes | GPUI, native Open dialog | Returned to Home. Opening Match database showed **C4 Original**. | Chrome still showed **C4 Changed** three seconds after PostgreSQL had the original name. Reloading the page showed **C4 Original**. |
| GPUI Save dialog, 24,140,244 bytes | Browser, backup file picker | Showed the success message. **Reload NeonDojo** reopened the app with **C4 Original** in Match database. | GPUI still showed **C4 Changed** when brought to the foreground. Leaving and returning to Match database showed **C4 Original**. |

After each restore, the original collection ID mapped to **C4 Original**, and PostgreSQL contained the same 89 library matches, four engine-duel series and 84 archived duel legs as before the rename. The observed issue affects the displayed list in a second process that was already open during replacement. [Documented restore flow](../reference/extras.md#database-backup)

## Automatic refresh follow-up

On 30 November 2026, the Mac mini M4 Pro ran the packaged GPUI app and the production browser build from `745e4045` with the peer-refresh fix applied. The two processes shared a disposable copy of the original C4 database. Each client exported a fresh archive while the collection was named **C4 Original**. The driver renamed that same collection to **C4 Changed** before each restore.

| Restoring client | Already-open Match database in the other client |
| --- | --- |
| GPUI restored the browser export | Chrome showed **C4 Changed** before the restore and **C4 Original** at the three-second observation, with the same page open throughout. |
| Chrome restored the GPUI export | The existing GPUI Library showed **C4 Original** when inspected after restore. The driver took a window capture without clicking or navigating in GPUI. |

PostgreSQL confirmed the original collection ID and name, 89 library matches, four series and 84 duel legs after each restore. The changed name had been visible before each replacement.
