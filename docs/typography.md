# UI typography

In the macOS app, use the helpers in `NeonTypographyExt` for workspace text, dialogs, and previews. For example, `text_panel()` styles a panel heading and `text_body()` styles ordinary text. The token names in the table come from the retired browser client and name the same roles. [Native type scale and helpers](https://github.com/HendrikReh/neondojo/blob/main/crates/neondojo-desktop/src/theme.rs)

| Role                  | Size  | Token                       | Weight                |
| --------------------- | ----- | --------------------------- | --------------------- |
| Page title            | 24 px | `--font-size-page`          | 600                   |
| Panel/section heading | 14 px | `--font-size-panel`         | 600                   |
| Preview subject       | 16 px | `--font-size-subject`       | 600                   |
| Dialog title          | 20 px | `--font-size-dialog`        | 600                   |
| Active study question | 18 px | `--font-size-question`      | 600                   |
| Body text             | 13 px | `--font-size-body`          | 400                   |
| Field values          | 13 px | `--font-size-control`       | 400                   |
| Ordinary button       | 13 px | inherits body size          | 500                   |
| Field label           | 12 px | `--font-size-label`         | 500                   |
| Table content         | 12 px | `--font-size-table`         | 400; emphasis 500/600 |
| Table heading         | 11 px | `--font-size-table-heading` | 600                   |
| Secondary text        | 11 px | `--font-size-meta`          | 400                   |
| Compact metadata      | 10 px | `--font-size-micro`         | 400                   |
| Play scoreboard score | 34 px | none (native only)          | 700                   |

The shared sans-serif stack `--font-ui` is `Inter, ui-sans-serif,
-apple-system, BlinkMacSystemFont, 'Segoe UI', sans-serif`. It uses an
available system font; the app does not download Inter. On macOS the November
2026 browser audit resolved it to SF. The weight tokens `--font-weight-normal`, `-medium`,
`-semibold` and `-bold` are 400, 500, 600 and 700.
Table headings use normal casing and tracking. Italics are not a default UI
role.

Position IDs and code use the shared monospace stack `--font-mono`, including
the exact position-search input. Board SVG lettering and BGBlitz theme artwork retain
their own fonts. Table actions inherit the table size. Compact metadata and icon
controls can use smaller roles without changing ordinary form controls.

The November 2026 rendered audit found serif page titles ranging from 25–30 px,
a 21 px sans-serif Study title, differing table weights/sizes and form controls
between 11–14 px. These were normalized to the shared roles. Note editors already
inherited the UI family; their size is now the shared 13 px field size.

Different text roles remain visually distinct to preserve the dense analysis
hierarchy.

## Brand assets

The [desktop logo](assets/neondojo-logo.svg) supplies the app icon and the
handbook header. The name beside it uses the shared font stack. Use the
[transparent SVG](assets/neondojo-logo-transparent.svg) on dark backgrounds.
The [favicon](assets/favicon.svg) keeps the dark tile and omits the glow
so the gate stays distinct at tab size.

The handbook uses the [GitHub social preview](assets/github-social-preview.png)
for shared links. The 1280 × 640 preview uses the README banner’s outlined
lettering and the transparent logo. To regenerate the PNG, run
`resvg assets/github-social-preview.svg assets/github-social-preview.png`
from the repository root. To update the repository preview on GitHub, upload
the PNG under **Settings → Social preview → Edit → Upload an image…**.
