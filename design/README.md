# Designs

The web panel and iOS app are designed in [OpenPencil](https://openpencil.dev) before they are built. The design documents live on the team's OpenPencil Cloud server, in the PIXELZX workspace, not in this repository:

| Design | Document |
|---|---|
| Genesis X — Web panel | https://opc.pixelzx.com/documents/dd740b93-2f79-4425-b456-5a25cfb7d2a6 |
| Genesis X — iOS app | https://opc.pixelzx.com/documents/7780a5d4-9fb7-40fb-8d1b-c7f094513494 |

Open a document to view or edit it. Agents reach the same documents through the server's MCP endpoint (`claude mcp add --transport http openpencil https://opc.pixelzx.com/mcp`), while someone has the document open in OpenPencil.

The PNG exports of each frame stay here, for docs and review:

- `screens/` — web panel frames
- `screens-ios/` — iPhone, iPad and Mac frames
- `logo/` — the logo

When you add a frame, export it as a PNG numbered after the highest one in its folder.
