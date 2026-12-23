# Public page

The page at https://pixelzx0.github.io/genesis-x/ (Korean) and `/en/` (English). `.github/workflows/pages.yml` builds and publishes it when `site/` or `design/` changes on main.

```bash
cd site
npm ci
npm run build                          # → site/dist
python3 -m http.server -d dist 8000    # http://localhost:8000
```

- `template.html`: the page, with `{{key}}` where text goes.
- `strings/ko.json`, `strings/en.json`: the text. The build fails on a missing or unused key. Values are HTML, so write `&amp;` and `&lt;`.
- `style.css`: colours and type follow the web panel.
- `og.png`: the 1200 × 630 picture shown when someone shares a link.

Screens, characters and the logo come from `design/` at build time. To show another, use its path in `template.html` (`{{root}}design/…`) and the build copies it.
