# Vendored icon set — Pictogrammers Material Design Icons (MDI)

Source: @mdi/svg 7.4.47 via cdn.jsdelivr.net (files `svg/<name>.svg`),
retrieved 2026-10-18. Upstream: https://pictogrammers.com/library/mdi/
License: Apache-2.0 (see LICENSE-APACHE-2.0).

File names map 1:1 to the `Icon` enum asset stems in
`crates/dc-ui/src/ribbon.rs` (`Icon::asset`). MDI names per file:

| file | MDI icon |
|---|---|
| save | content-save |
| undo | undo |
| redo | redo |
| open | folder-open-outline |
| new | file-document-outline |
| paste | content-paste |
| cut | content-cut |
| copy | content-copy |
| painter | format-paint |
| fonta | format-text |
| bold | format-bold |
| italic | format-italic |
| underline | format-underline |
| bucket | format-color-fill |
| pen | draw |
| bringfront | arrange-bring-forward |
| sendback | arrange-send-backward |
| align | format-align-left |
| rotate | rotate-right |
| group | group |
| container | vector-square |
| callout, comment | comment-text-outline |
| field | code-json |
| spell | spellcheck |
| datagraphic | chart-bar |
| link | link-variant |
| refresh | refresh |
| swimlane | view-column-outline |
| check | check |
| picture | image |
| onlinepic | web |
| orientation | swap-horizontal-bold |
| pointer | cursor-default-outline |
| hand | hand-back-right-outline |
| textbox | text-box-outline |
| newpage | file-document-plus-outline |
| theme | palette |
| fit | fit-to-screen |
| magnify-expand | magnify-expand |
| help-circle-outline | help-circle-outline |
| zoomin | magnify-plus |
| zoomout | magnify-minus |
| grid | grid |
| rulers | ruler-square |
| shapes | shape |
| shape-outline | shape-outline (Editing ▸ Change Shape — the observed Visio 2016 overlapping-shapes glyph, #418, 2026-12-22) |
| bullets | format-list-bulleted (Home ▸ Paragraph ▸ Bullets; vendored with the #626 arm sweep — the stem was mapped without a file) |
| layers | layers (Editing ▸ Layers, #115 phase 4, 2026-11-28; kept over the capture per #418's small-size check) |
| format-letter-case | format-letter-case (Text Case, #115 phase 4, 2026-11-28) |
| format-text-rotation-none | format-text-rotation-none (Text Direction, #115 phase 4, 2026-11-28) |
| macro | script-text-outline |
| shapesheet | table-edit |
| units | swap-horizontal |
| delete | trash-can-outline |
| lightbulb | lightbulb (Tell Me search box, 2026-10-22) |
| magnet | magnet (Snap & Glue, 2026-10-29) |
| connector | vector-line (Connector Tool, 2026-10-29) |
| selection-ellipse | selection-ellipse (Lasso Select, #110, 2026-10-31) |
| vector-point | vector-point (Connection Point tool, #108, 2026-10-31) |
| format-vertical-align-top | format-vertical-align-top (#110, 2026-10-29) |
| format-vertical-align-center | format-vertical-align-center (#110, 2026-10-29) |
| format-vertical-align-bottom | format-vertical-align-bottom (#110, 2026-10-29) |
| arrow-expand-horizontal | arrow-expand-horizontal (#110, 2026-10-29) |
| arrow-expand-vertical | arrow-expand-vertical (#110, 2026-10-29) |
| justify | format-align-justify (#252, 2026-11-09) |
| texttool | format-text (#252, 2026-11-09) |
| rect | rectangle-outline (#252, 2026-11-09) |
| selection-ellipse | selection-ellipse (#252, 2026-11-09; file present since #110 wave, now mapped) |
| line | vector-line (#252, 2026-11-09) |
| stamp | stamper (#252, 2026-11-09) |
| magnify-expand | magnify-expand (#252, 2026-11-09; file present since #110 wave, now mapped; Zoom Selection keeps the zoom affordance per #418) |
| magnify | magnify (Editing ▸ Find — the observed Visio 2016 plain-magnifier glyph, #418, 2026-12-22) |
| findreplace | find-replace (#252, 2026-11-09) |
| selectionpane | file-tree-outline (#252, 2026-11-09) |
| datetime | clock-outline (#252, 2026-11-09) |
| title | format-title (#252, 2026-11-09) |
| eye | eye (#252, 2026-11-09) |
| lock | lock-outline (#252, 2026-11-09) |
| flip-vertical | flip-vertical (#149 mini-toolbar Flip flyout, 2026-11-14) |
| projector | projector (Presentation Mode, #209 2026-11-27) |
| play | play (Slide Show, #130 2026-11-27) |
| cog | cog (Options ▸ General header, #396 2026-11-27) |
| tune | tune (Options ▸ Advanced header, #396 2026-11-27) |
| tab | tab (Options ▸ Customize Ribbon header, #396 2026-11-27) |
| dock-top | dock-top (Options ▸ Quick Access Toolbar header, #396 2026-11-27) |
| puzzle | puzzle (Options ▸ Add-ins header, #396 2026-11-27) |
| translate | translate (vendored since #246; mapped for the Options ▸ Language header, #396 2026-11-27) |
| code-tags | code-tags (Visual Basic / View Code, #212 Developer ribbon, 2026-11-29) |
| record | record (Record Macro, #212, 2026-11-29) |
| pause | pause (Pause Recording, #212, 2026-11-29) |
| shield-check-outline | shield-check-outline (Macro Security, #212, 2026-11-29) |
| pencil-ruler | pencil-ruler (Design Mode, #212, 2026-11-29) |
| table-cog | table-cog (Properties, #212, 2026-11-29) |
| cursor-default-click-outline | cursor-default-click-outline (Add-ins ▸ Insert dropdown, #212, 2026-11-29) |
| rename-box | rename-box (Shape Name, #212, 2026-11-29) |
| pin | pin (Drawing Explorer footer pin, #212, 2026-11-29) |
| window-close | window-close (Drawing Explorer footer close, #212, 2026-11-29) |
| cloud-download | cloud-download-outline (New-gallery card not yet downloaded, #111, 2026-11-29) |
| key | key (External Data window, primary-key column header, #32 W2.8, 2026-12-20) |

Posters note: MDI is an open-source set, not Microsoft artwork; the
cleanroom rule (no Microsoft assets) still holds. Fluent UI icons were
considered and rejected as default for being Microsoft artwork (their
MIT license would permit use, but the project posture avoids shipping
Microsoft bytes).
