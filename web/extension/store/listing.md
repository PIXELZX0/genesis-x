# Store listing

Icons: `chrome-icon-128.png` (Chrome Web Store, with the margin it asks for), `firefox-icon-128.png` (addons.mozilla.org), `icon-512.png` (anything larger).

## 한국어

**이름:** Genesis X

**요약**

어느 페이지에서든 옆에서 Genesis X 에이전트와 대화하고, 허용하면 에이전트가 이 브라우저를 사용할 수 있습니다.

**설명**

Genesis X 에이전트를 브라우저 옆에 두고 쓰세요. 보고 있는 페이지를 바로 물어보고, 허용한 사이트에서는 에이전트에게 일을 맡길 수 있습니다.

이 확장을 쓰려면 Genesis X 서버와 계정이 필요합니다.

페이지 옆에서 채팅
• 사이드 패널에서 에이전트와 대화합니다.
• 보고 있는 페이지의 텍스트나 스크린샷을 버튼 하나로 첨부합니다.
• 페이지나 선택한 글을 우클릭해서 보냅니다.

에이전트가 내 브라우저 사용
• 에이전트가 페이지를 읽고, 클릭하고, 입력합니다.
• 처음에는 꺼져 있고, 직접 켜야 동작합니다.
• 새 사이트마다 먼저 묻습니다: 허용 안 함, 이번만, 항상 허용.
• 허용한 사이트는 설정에서 언제든 지울 수 있습니다.

에이전트가 할 수 없는 일
• 비밀번호, 인증번호, 카드 정보 칸을 읽거나 채우기
• 허용하지 않은 사이트의 탭 제목이나 주소 보기

보낸 메시지와 페이지, 에이전트가 읽은 내용은 직접 연결한 Genesis X 서버로 전송됩니다. 서버 설정에 따라 AI 모델 제공업체로도 전달될 수 있습니다.

## English

**Name:** Genesis X

**Summary**

Chat with your Genesis X agents beside any page, and let them use this browser when you allow it.

**Description**

Keep your Genesis X agents beside the page you are on. Ask about what you are reading, and hand over work on the sites you allow.

You need a Genesis X server and an account on it.

Chat beside any page
• Talk to your agents in the side panel.
• Attach the page's text or a screenshot with one button.
• Right-click a page or a selection to send it.

Agents in your browser
• Agents can read pages, click and type.
• This is off until you turn it on.
• They ask before each new site: Don't allow, This time or Always.
• Remove a site in Settings whenever you like.

What agents cannot do
• Read or fill in passwords, one-time codes and card details
• See the titles or addresses of tabs on sites you have not allowed

Messages and pages you send, and what agents read, go to the Genesis X server you connect to. Depending on how that server is set up, they may also be passed to an AI model provider.

## Chrome: privacy tab

**Single purpose:** Work with the user's Genesis X agents from the browser: chat about the current page, and let the agents act on pages the user allows.

| Permission | Why |
| --- | --- |
| `storage` | Keeps the server address, the sign-in and the list of allowed sites. |
| `tabs` | Names the current page in the panel, and lets agents list, open and close tabs on allowed sites. |
| `activeTab` | Reads the current page when the user sends it from the menu. |
| `scripting` | Reads the page's text, and clicks and types on allowed sites. |
| `contextMenus` | Adds the menu items that send a page or a selection. |
| `alarms` | Reconnects to the user's server if the connection drops. |
| `sidePanel` | Shows the chat beside the page. |
| `<all_urls>` (optional) | Asked for only when needed. Agents can be used on any site the user picks, so the sites are not known in advance. Screenshots for agents need access to all sites. |

**Remote code:** No. All code is in the package.

**Data used:** authentication information, personal communications, web history (addresses of pages sent or used), website content.

## Firefox: notes to reviewers

The `innerHTML`, `document.write` and `import()` warnings come from bundled libraries, not from the extension's own code, which has none of them:

- React DOM: its script element creation, and its support for `dangerouslySetInnerHTML`, which the extension does not use.
- `decode-named-character-reference`: decodes a character reference in a detached element and reads its text.
- `hast-util-from-html-isomorphic`: parses KaTeX's output in a detached `<template>`, for math in messages.
- micromark: `document().write()` is a method of its Markdown parser, not the DOM's.
- React Router: `import()` of route modules in framework mode, which the extension does not use.

Build: `cd web && npm ci && node extension/build.mjs --zip`. Output: `web/extension/dist/`.
