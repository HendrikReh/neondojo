# Consistent action icons

In the macOS app, select an `ActionIconName` for the action button. The desktop crate maps each name to a bundled SVG. [Desktop icon catalog](https://github.com/HendrikReh/neondojo/blob/main/crates/neondojo-desktop/src/ui/icons.rs)

NeonDojo uses [Lucide Outline](https://lucide.dev/icons/) with a stroke width of 1.5 on a 24 × 24 SVG grid. The stroke width scales with the displayed icon size. Compact routine actions use an icon with a tooltip, while important game actions and primary form actions use an icon with text. Tooltips appear on hover and keyboard focus.

| User action | Lucide icon | Meaning |
| --- | --- | --- |
| Save | [save](https://lucide.dev/icons/save) | Save changes |
| Undo / Step back | [undo-2](https://lucide.dev/icons/undo-2) | Revert the last unconfirmed step |
| Hint | [lightbulb](https://lucide.dev/icons/lightbulb) | Help with the current decision |
| Delete | [trash](https://lucide.dev/icons/trash) | Delete the selected item |
| Add | [plus](https://lucide.dev/icons/plus) | Create or add a new item |
| Export | [download](https://lucide.dev/icons/download) | Download a file from NeonDojo |
| Import | [upload](https://lucide.dev/icons/upload) | Bring a file into NeonDojo |
| Resume game | [play](https://lucide.dev/icons/play) | Resume a saved game |
| Open | [folder-open](https://lucide.dev/icons/folder-open) | Open an existing match or file |
| Search | [search](https://lucide.dev/icons/search) | Search the collection |
| Edit | [pencil](https://lucide.dev/icons/pencil) | Change existing details |
| Copy | [copy](https://lucide.dev/icons/copy) | Create a copy |
| Refresh | [refresh-cw](https://lucide.dev/icons/refresh-cw) | Reload the current state |
| Settings | [settings](https://lucide.dev/icons/settings) | Open the configuration |
| Close / Cancel | [x](https://lucide.dev/icons/x) | Close the current view |
| Confirm | [check](https://lucide.dev/icons/check) | Confirm a selection or change |
| Collapse / expand side panel | [panel-left-close](https://lucide.dev/icons/panel-left-close) / [panel-left-open](https://lucide.dev/icons/panel-left-open) | Shrink a side panel to a rail or restore it |

Display rules: include Lucide icons through `ActionIcon`, at 20 px by default in buttons. Use rounded line caps and inherit the text color of the surrounding element. Show icon and text together on primary actions; use icon-only buttons only for well-known, space-critical actions with an understandable accessible name and a tooltip. Toolbar buttons and choices share one height, 32 px (`CONTROL_HEIGHT`), and compact choices inside panels use 24 px (`CONTROL_HEIGHT_SMALL`), the minimum target size in WCAG 2.2. Primary actions are filled with the accent color, secondary actions with the neutral surface, and actions that only open or navigate stay quiet. Switches (`ActionButton::toggle`) are highlighted while on. A choice of one from a few uses `ChoiceGroup`, with a visible label where the options alone do not name what they change. Use red for destructive actions and the accent color for the main action currently available, and keep disabled actions recognizable. Do not mix with emoji or filled icons.
