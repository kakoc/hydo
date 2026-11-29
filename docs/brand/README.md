# hydo's logo and colors

This folder holds hydo's logo files and the colors that hydo's pages, videos, and reports use.
Write the name in lowercase, `hydo`, also at the start of a sentence and in a title.

## The files

| File | What it is |
|---|---|
| `hydo-wordmark-on-dark.svg` | The name as a logo, for a dark background. |
| `hydo-wordmark-on-light.svg` | The name as a logo, for a light background. |
| `hydo-icon-on-dark.svg` | The icon, for a dark background, with a transparent background. |
| `hydo-icon-on-light.svg` | The icon, for a light background, with a transparent background. |
| `hydo-app-icon-dark.svg` | The icon on a dark rounded square, for an app. |
| `hydo-app-icon-light.svg` | The icon on a light rounded square, for an app. |

The wordmark is the name set in Space Grotesk at weight 700 (SIL Open Font License). Its y is
one start that splits into two runs. The letters are outlines, so a file needs no font.

The icon is three runs from one start. The middle run has an orange square, a crash, and one run
ends in red, a broken promise.

Each file for a dark background differs from its twin for a light background in the ink color
only. `README.md` at the repository root shows the wordmark that matches the reader's GitHub
theme.

## Where hydo uses them

The pages that hydo writes have the icon in their header and as their favicon. These pages are
`hydo report --html`, `hydo ci page`, the live map of `hydo explore --live`, and the guided
video of `hydo report --video`. The pages load nothing, so the icon is inline SVG in the header
and a `data:` URI in the favicon.

The program carries a copy of the two icon files in `hydo/crates/hydo-explore/src/brand/`. The
test `brand::tests::the_icons_are_the_brand_files` of hydo-explore fails when a copy differs
from the file in this folder.

## The colors

Each color has one meaning everywhere: in the logo, the videos, and the reports.

| Name | Hex | Meaning |
|---|---|---|
| ink on dark | `#dfe5ee` | Lines and letters on a dark background. |
| ink on light | `#1b2230` | Lines and letters on a light background. |
| background dark | `#0b0e13` | The dark background. |
| background light | `#f4f6f9` | The light background. |
| crash | `#ff9a3c` | A crash, and the icon's square. |
| power cut | `#ffc93c` | A power cut. |
| clock jump | `#a78bfa` | A jump of the clock. |
| network cut | `#4aa8ff` | A cut of the network. |
| broken promise | `#ff4d5e` | A failure, and the end of the icon's lower run. |
| passed | `#2fd39a` | New code reached, and a passing run. |
