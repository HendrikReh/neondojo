# Track C4 — Cross-client backup and restore

**Both restore directions recovered the saved data. Both clients showed refresh friction when the other client performed the restore.** The 30 November 2026 check used the packaged GPUI app and production browser build at `fcede8b0` on the Mac mini M4 Pro. Both connected to the same isolated PostgreSQL database.

A dedicated collection named **C4 Original** existed when each client exported its backup. Before each restore, the driver renamed that same collection **C4 Changed** through the application API and verified the changed name in Match database. Both clients checked the incoming archive and displayed a replacement preview before restoring. Renaming the collection preserved the match count, so the collection ID and name provided a separate check on the recovered data.

| Archive source | Restoring client | Result in restoring client | Result in other open client |
| --- | --- | --- | --- |
| Browser download, 24,140,245 bytes | GPUI, native Open dialog | Returned to Home. Opening Match database showed **C4 Original**. | Chrome still showed **C4 Changed** three seconds after PostgreSQL had the original name. Reloading the page showed **C4 Original**. |
| GPUI Save dialog, 24,140,244 bytes | Browser, backup file picker | Showed the success message. **Reload NeonDojo** reopened the app with **C4 Original** in Match database. | GPUI still showed **C4 Changed** when brought to the foreground. Leaving and returning to Match database showed **C4 Original**. |

After each restore, the original collection ID mapped to **C4 Original**, and PostgreSQL contained the same 89 library matches, four engine-duel series and 84 archived duel legs as before the rename. The observed issue affects the displayed list in a second process that was already open during replacement. [Documented restore flow](../reference/extras.md#database-backup)
