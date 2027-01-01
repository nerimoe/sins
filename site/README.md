# The website of sins

A [VitePress](https://vitepress.dev) site: the home page and the manual for players, in `zh/`.
`zh/` is served from the root, so that another language can have a folder of its own.

```powershell
bun install
bun run docs:dev      # http://localhost:5173
bun run docs:build    # .vitepress/dist
```

A push to `main` that changes something here deploys it to https://sins.neri.moe, the Cloudflare Worker `sins-site`: Cloudflare follows the repository (Workers Builds, under **Settings** > **Build** of the Worker), runs `bun run docs:build` and `bun run deploy` in `site`, and says how it went at the commit. By hand, after `docs:build`: `bun run deploy`.

The manual for those who write plugins is `docs/` of the repository; the site links there.
