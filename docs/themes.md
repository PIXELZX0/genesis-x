# Themes

A theme changes how the web panel looks: the **CSS and HTML of the whole panel, or of single pages**. Pick one under **Themes**. The choice is yours alone, in one organization; people who chose none see the organization's default, which owners and admins set (**… › Default for the organization**). Dark, Light, Midnight and one that follows the device are built in. [Plugins](plugins.md#the-panel-themes-pages-and-changes) add others.

Owners and admins make themes under **Themes › New theme**: pick **All pages** or one page, write its CSS and HTML, and see the panel beside it change. A theme from the panel can load `data:` URLs only; one from a plugin can also load the plugin's own pictures and fonts.

If a theme hides something you need, open any page with `?theme=off`. That tab then shows the panel without themes and plugins' changes until you turn them on again. The Themes page never takes a theme's HTML.

## CSS

The CSS comes after the panel's own and outside its layers, so it wins over the panel's classes. Most of a theme is variables:

```css
:root {
  color-scheme: light;        /* for scroll bars and form controls */
  --color-bg: #ffffff;        /* the page */
  --color-surface: #f4f4f5;   /* bars, dialogs, what the pointer is on */
  --color-raised: #e9e9eb;
  --color-sunken: #fafafa;    /* panels, code */
  --color-canvas: #ececef;    /* behind widgets */
  --color-line: #e2e2e5;  --color-line-strong: #c4c4c9;  --color-field: #85858d;
  --color-ink: #18181b;   --color-on-ink: #ffffff;       /* main buttons, and text on them */
  --color-fg: #18181b;    --color-fg-2: #4b4b52;         --color-fg-3: #63636b;
  --color-ok: #116b33;    --color-idle: #63636b;  --color-err: #c81e1e;  --color-warn: #a14a05;  --color-run: #1d5fd1;
  --font-sans: …;  --font-mono: …;  --radius-ui: 6px;  --radius-card: 14px;
}
```

To reach elements, use these attributes. The panel's class names change between versions.

| Selector | What it is |
|---|---|
| `[data-gx='sidebar']`, `[data-gx='tabbar']` | The navigation, on wide screens and on phones |
| `main[data-page='/agents']` | The page area, with the first part of its address |
| `[data-gx='page']`, `[data-gx='page-header']`, `[data-gx='panel']`, `[data-gx='dashboard']` | A page's content, its title row, a boxed part, the dashboard's columns |
| `[data-gx='button']` (with `[data-variant='primary']`, `secondary`, `ghost`, `danger`), `[data-gx='input']`, `[data-gx='dialog']` | Controls |

`@import` and addresses elsewhere are refused: CSS from another site could read what people type.

## HTML

The HTML is a template that goes around what is there:

| Element | Stands for |
|---|---|
| `<gx-page></gx-page>` | In a page's HTML, the page as it was; without it your HTML takes the page's place. In the HTML for all pages, where the pages go (needed) |
| `<gx-sidebar></gx-sidebar>`, `<gx-tabbar></gx-tabbar>` | The navigation, in the HTML for all pages. Leave them out to make your own with links |
| `<gx-block name="nodes"></gx-block>` | A block of the dashboard: `needs`, `working`, `recent`, `workspace`, `nodes`, `tokens` |
| `<gx-text of="user.name"></gx-text>` | `user.name`, `org.name` or `date` |
| `<gx-frame page="open" height="200"></gx-frame>` | A page of the same plugin (plugins only) |

Text, lists, tables, pictures, links and SVG work, with `class`, `style`, `id`, `data-*` and `aria-*`. Scripts, event handlers, forms and frames are left out. Links to the panel (`<a href="/agents">`) open without loading it again, and the one for the current page has `aria-current="page"`. The panel's area is a row on wide screens and a column on phones.

Pages are named by their path: `/agents` is the list, `/agents/:id` one agent, `/chat/*` everything under `/chat`, `/` the dashboard.

## The dashboard

The pencil on the Overview page arranges the dashboard: drag blocks, move them with their buttons, take them off, and add others, among them your [widgets](agents.md) and blocks of plugins. Everyone has a dashboard of their own in each organization. **Reset** goes back to the standard one.

## In the API

| | |
|---|---|
| `GET /api/orgs/{org}/themes` | Every theme, with `chosen` and `org_theme` |
| `PUT /api/orgs/{org}/look` | `{"theme": "builtin:light"}` for yourself, `{"org_theme": …}` for the organization (admins); null for none |
| `POST /api/orgs/{org}/themes`, `GET`, `PUT`, `DELETE /api/themes/{id}` | The organization's own themes: `{"name", "description", "files": {"css", "html", "pages": {"/agents": {"css", "html"}}}}` (admins, except `GET`) |
| `GET`, `PUT /api/orgs/{org}/dashboard` | `{"main": ["needs"], "side": ["nodes", "widget:<id>", "page:<plugin>/<name>"], "composer": true}`; null for the standard one |
