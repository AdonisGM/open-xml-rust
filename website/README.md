# open-xml-rust documentation site

Built with [Starlight](https://starlight.astro.build). Pages are in
`src/content/docs/`; the sidebar is configured in `astro.config.mjs`.

```text
npm ci
npm run dev      # http://localhost:4321/open-xml-rust/
npm test         # unit tests; every <Snippet> of every page resolves
npm run build    # dist/, then every internal link is checked
```

## Rules

- **No hand-written Rust in pages.** Show code with
  `<Snippet file="crates/…/examples/x.rs" region="name" />`. Regions are
  marked in the source with `// ANCHOR: name` and `// ANCHOR_END: name`; the
  examples are compiled by `cargo test`, so samples always match the API.
  `npm test` fails on a `rust` code fence in a page.
- **Relative links between pages** (`../excel/`). The site is served under
  `/open-xml-rust/`, and Markdown links are not rewritten, so `/guides/x/`
  would break once deployed; `npm run build` rejects such links.
- The API reference (rustdoc) is added under `/api/` by the deploy workflow
  (`.github/workflows/docs.yml`); it is not part of the local build.
