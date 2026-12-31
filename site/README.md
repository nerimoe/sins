# The website of sins

A [VitePress](https://vitepress.dev) site: the home page and the manual for players, in `zh/`.
`zh/` is served from the root, so that another language can have a folder of its own.

```powershell
bun install
bun run docs:dev      # http://localhost:5173
bun run docs:build    # .vitepress/dist
bunx wrangler deploy  # https://sins.neri.moe, what docs:build made
```

The manual for those who write plugins is `docs/` of the repository; the site links there.
