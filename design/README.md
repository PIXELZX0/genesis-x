# Designs

The web panel, iOS app and Android app are designed in [OpenPencil](https://openpencil.dev) before they are built. The design documents live on the team's OpenPencil Cloud server, in the PIXELZX workspace, not in this repository:

| Design | Document |
|---|---|
| Genesis X — Web panel | https://opc.pixelzx.com/documents/dd740b93-2f79-4425-b456-5a25cfb7d2a6 |
| Genesis X — iOS app (its Android page holds the Android app) | https://opc.pixelzx.com/documents/7780a5d4-9fb7-40fb-8d1b-c7f094513494 |

Open a document to view or edit it. Agents reach the same documents through the server's MCP endpoint (`claude mcp add --transport http openpencil https://opc.pixelzx.com/mcp`), while someone has the document open in OpenPencil.

The PNG exports of each frame stay here, for docs and review:

- `screens/` — web panel frames, and the browser extension's (135–139)
- `screens-ios/` — iPhone, iPad, Mac and Apple Watch frames
- `screens-android/` — Android phone frames (412 × 915 dp, exported at 2×)
- `logo/` — the logo
- `widgets/samples.json` — the six custom widgets the designs show (layout, data, agent and refresh), in the format agents write (`crates/gx-server/src/widgets.rs`). The server's and GXKit's tests check them, so the designs never show a widget the format cannot draw.
- `characters/` — the eight characters agents appear as, 512 px, with the program that renders them. After changing a shape, colour or face in `render.c`, run `sh design/characters/render.sh`: it also updates the pictures in the web panel and the iOS app. The apps get paint maps, not finished pictures, and colour them themselves, so an agent's character can have any colour; `render.c` gives the formula, and a character's own colour is in `LOOKS` there, in `OWN` in `Character.tsx` and in `Characters.own` in `ios/Shared/Characters.swift`. Keep them plain: one lump of clay, two eyes and a smile, with no limbs, ears or things worn. A new character goes in `render.c`, `render.sh`, `CHARACTERS` in `crates/gx-server/src/api/agents.rs`, `web/src/components/Character.tsx` and `ios/Shared/Characters.swift`, and needs a `character.<id>` name in `web/src/i18n`.

When you add a frame, export it as a PNG numbered after the highest one in its folder.
