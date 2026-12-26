# Logo design process

The current logo is in [`../logo`](../logo/overview.png). This folder keeps the
drafts and the reasons for dropping them. The logo is not used anywhere yet.

| Step | Files | Outcome |
|---|---|---|
| Original playground logo | `../logo.svg`, `../logo-white.svg` | Extracted from the playground page |
| Starting idea | `../Indigo-Schild mit M, Ring und Haken.png` | Shield with M is close to McAfee, shield with check to AdGuard |
| A to E | `preview.png` | C (record) and D (check inside the M) taken further |
| F, G, J | `preview-round-2.png`, `j-final/` | Dropped: blue-green M with a check is common, says nothing about decisions, narrow gaps |
| K, L, M | `preview-round-3.png` | L chosen: three options, the chosen one becomes a record |
| Final L | `../logo/` | Check cut out of the record, stockier legs, indigo and teal |

## Open before publishing

* Name: "MGUARD" is a registered US trademark (no. 3678383, class 9) for
  security products. Have a possible conflict with "madrguard" assessed.
* Figurative mark: only brief web searches were done. Run an image search in
  TMview and the WIPO Global Brand Database.

## Scripts

`scripts/` holds the generators as they were used. Run them from the repository
root with a working directory as the only argument. Scripts 3 and 5 need
`fonttools` and `font/Outfit.ttf` (SIL Open Font License) in that directory.
They write the SVGs plus HTML pages, which headless Chrome rendered to PNG.
Script 3 writes to `docs/images/logo`, so running it overwrites the final logo.
