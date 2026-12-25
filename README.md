# Aurahub

Video streaming and creator platform built with **Rust (Axum)**, **SvelteKit 5 (Runes + Tailwind CSS v4)**, **PostgreSQL**, **Valkey (Redis)**, **Apache Kafka (`krafka`)**, **OpenSearch**, and optional **MongoDB** scraper sync.

---

## Architecture

```mermaid
graph TD
    User["Browser (SvelteKit 5)"]

    subgraph API ["Rust / Axum Backend (:8080)"]
        Router["REST API & Auth (bouncer / doors)"]
        SSE["Notifications SSE (/api/notifications/stream)"]
        Owls["Background Workers (owls.rs)"]
        Forager["MongoDB Sync Worker (forager.rs)"]
    end

    subgraph Data ["Data & Messaging"]
        PG[("PostgreSQL (sqlx)")]
        Valkey[("Valkey / Redis")]
        Kafka{{"Apache Kafka (krafka)"}}
        OS[("OpenSearch (aurahub_videos)")]
        Mongo[("MongoDB (links read-only / synced_titles)")]
    end

    subgraph External ["External Media"]
        Stream["Aura Worker / Streamtape"]
        Img["FreeImage.host"]
    end

    User -->|"REST + Cookie/JWT"| Router
    User -->|"Live SSE"| SSE
    User -->|"Embedded Player"| Stream

    Router --> PG
    Router --> Valkey
    Router --> Kafka
    Router --> OS
    Router --> Stream
    Router --> Img

    Kafka --> Owls
    Owls --> PG
    Owls --> OS
    Owls --> Stream

    Forager -->|"Read links / reconcile synced_titles"| Mongo
    Forager -->|"Sequential remote upload (5s poll)"| Stream
    Forager --> PG
    Forager --> Kafka
```

### Kafka topics & workers
- `aurahub.video.views` → batched view flusher + watch history/activity updates
- `aurahub.video.lifecycle` → OpenSearch indexer (`?refresh=wait_for` on delete for search consistency)
- `aurahub.batch-upload-jobs` → parallelized batch remote upload worker (`Semaphore(6)`)
- `aurahub.notifications` → notification dispatch / real-time SSE hub
- **Auto-refresh scheduler** → renews videos approaching Streamtape's 28-day inactivity window
- **Forager (`forager.rs`)** → every 15 minutes reconciles PostgreSQL `videos` into MongoDB `synced_titles` (unique index on `normalized_title`, includes `source`: `'user'` or `'crawler'`), reads `links` **read-only**, deduplicates strictly by normalized title (`LOWER(TRIM(title))`), uploads sequentially with Streamtape rate-limit backoff and 10s cooldown, and polls `/remote/status` every **5 seconds** until definitive `finished`/`error` (30s→60s→120s backoff on rate limits).

---

## Current Features

- **Frontend UI:** Quiet monochrome design system (`Instrument Sans`, light & dark themes, `#1F4FD8` / `#7C9DFF` accent, 4px spacing grid, 6px radii, circular avatars only), collapsible desktop sidebar, mobile bottom tabs, and auth-gated navigation.
- **Discovery & Playback:** Home 16:9 feed with shuffle seed, Shorts vertical feed, Subscriptions, Search (OpenSearch BM25 + PostgreSQL FTS/trigram fallback) & autocomplete with thumbnails, Watch page with theater mode (`T`), Up Next suggestions, likes, comments, and `favicon.ico` branding.
- **Library:** Watch History, Watch Later, Playlists (create/rename/privacy/reorder/remove), and real-time Notifications (SSE + bell dropdown + full page).
- **Uploads:** Direct chunked upload, single remote upload, and chunked batch remote upload (50-item frontend chunks, concurrent backend enqueue).
- **Creator Studio:** Dashboard with pagination (`total`, `totalPages`, selectable page size), bulk visibility/adult/delete actions, metadata editor, and Analytics.
- **Adult Content Safety:** Explicit opt-in 18+ toggle in Settings (`/profile`), top-bar Safe/18+ switch when enabled, and Watch-page gating.
- **Admin Console (`/admin`):**
  - Stats, video/user moderation (cascade cleanup across PostgreSQL, OpenSearch, Streamtape, and Valkey).
  - Manual renewal cycle trigger and Valkey cache flush.
  - Platform kill switches (`maintenance_mode`, `freeze_uploads`, `freeze_registration`, `freeze_comments`, `freeze_streaming`).
  - **Forager controls:** live status, progress, **Run Now**, **Stop Cycle**, and persisted **Pause / Resume** (`forager_paused`).
  - **Danger Zone:** `POST /api/admin/actions/wipe-all` (requires `WIPE_ALL_DATA`) clearing Kafka, PostgreSQL, OpenSearch, and Valkey while preserving schemas, mappings, and topics.
- **Video Source Tracking:** `videos.source` (`'user'` default, `'crawler'` set by Forager), indexed in PostgreSQL and mirrored into MongoDB `synced_titles`.

---

## Tech Stack

| Layer | Technology |
| --- | --- |
| Frontend | SvelteKit (Svelte 5 runes), TypeScript, Tailwind CSS v4, TanStack Query, Lucide Svelte, `@sveltejs/adapter-cloudflare` |
| Backend | Rust (edition 2024), Axum 0.8, Tokio, `sqlx` (PostgreSQL), `redis` (Valkey), `krafka` (pure-Rust Kafka), `mongodb` 3.11, `reqwest`, `jsonwebtoken`, `bcrypt` |
| Data & Infra | PostgreSQL, Valkey/Redis, Apache Kafka, OpenSearch, optional MongoDB (e.g. managed cloud services like Aiven) |
| External Media | Aura Worker / Streamtape (video hosting & streaming), FreeImage.host (image uploads) |

---

## Local Development

### Prerequisites
- **Rust** toolchain (`1.100+`; on Windows, MSVC Build Tools via `vcvars64.bat`)
- **Node.js** 18+ and `npm`
- Reachable **PostgreSQL** and **Valkey/Redis** instances (plus optional Kafka, OpenSearch, and MongoDB)

### 1. Backend
```bash
cd backend
cp .env.example .env   # fill in your credentials
cargo run
```
On startup the backend connects to PostgreSQL, runs `backend/schema.sql` idempotently (including backward-compatible `ALTER TABLE` migrations like `videos.source`), connects to Valkey, checks/creates the OpenSearch index if configured, and starts Kafka workers + Forager if configured.

Health endpoint: `GET http://localhost:8080/api/health`

Run backend tests & build:
```bash
cargo test --offline
cargo build --offline
```

### 2. Frontend
```bash
cd frontend
npm install
npm run dev
```
Open `http://localhost:5173`. Vite proxies `/api` requests to `VITE_BACKEND_URL` or `http://localhost:8080` ([vite.config.ts](frontend/vite.config.ts)). For production/remote backends, create `frontend/.env` with `PUBLIC_API_URL=https://your-backend-url/api`.

Check & build:
```bash
npm run check
npm run build
```

---

## Environment Variables (`backend/.env`)

See [backend/.env.example](backend/.env.example) for the template.

| Variable | Required | Default | Description |
| --- | --- | --- | --- |
| `PORT` | No | `8080` | HTTP server port |
| `DATABASE_URL` | Yes | `postgres://postgres:postgres@localhost:5432/aurahub?sslmode=disable` | PostgreSQL connection string |
| `VALKEY_URL` | Yes | `redis://localhost:6379/0` | Valkey / Redis URL (`rediss://` supported) |
| `JWT_SECRET` | Yes | — | Secret key for HS256 JWT tokens |
| `FRONTEND_ORIGINS` | No | `http://localhost:5173` | Allowed CORS origins (comma-separated) |
| `UPLOAD_FOLDER_ID` | No | — | Default Streamtape upload folder ID |
| `FREEIMAGE_API_KEY` | No | — | FreeImage.host API key for avatars/thumbnails |
| `KAFKA_BROKERS` | No | — | Comma-separated Kafka broker addresses |
| `KAFKA_USER` / `KAFKA_PASSWORD` | No | — | SASL credentials (e.g. Aiven) |
| `KAFKA_AUTH_METHOD` | No | `scram-sha-256` | `scram-sha-256`, `scram-sha-512`, or `plain` |
| `KAFKA_INSECURE_SKIP_VERIFY` | No | `false` (`true` if SASL without CA cert) | Skip Kafka TLS verification |
| `OPENSEARCH_URL` | No | — | OpenSearch endpoint (falls back to PostgreSQL search if unset) |
| `OPENSEARCH_USER` / `OPENSEARCH_PASSWORD` | No | — | OpenSearch auth |
| `OPENSEARCH_INSECURE_SKIP_VERIFY` | No | `false` | Skip OpenSearch TLS verification |
| `MONGO_URI` | No | — | Enables Forager sync (must include database name) |
| `MONGO_COLLECTION` | No | `links` | Source scraper collection (read-only) |
| `MONGO_SYNC_COLLECTION` | No | `synced_titles` | Sync tracking collection (read/write + unique index) |
| `MONGO_SYNC_UPLOADER_ID` | No | Oldest admin user | UUID assigned to Forager-uploaded videos |
| `MONGO_SYNC_CATEGORY` | No | `Other` | Default category for synced videos |
| `MONGO_SYNC_VISIBILITY` | No | `public` | `public`, `unlisted`, or `private` |
| `MONGO_SYNC_IS_ADULT` | No | `true` | Mark synced videos as 18+ |
| `MONGO_SYNC_IS_SHORT` | No | `false` | Mark synced videos as Shorts |

---

## Project Structure

```text
Aurahub/
├── README.md
├── backend/
│   ├── Cargo.toml / Cargo.lock
│   ├── Dockerfile                  # rust:1.100-slim-bookworm + debian:bookworm-slim
│   ├── .dockerignore
│   ├── .env.example
│   ├── schema.sql                  # Idempotent PostgreSQL schema & migrations
│   └── src/
│       ├── main.rs                 # Entrypoint, TLS provider, graceful shutdown
│       ├── pantry.rs               # Environment configuration
│       ├── heart.rs                # Shared AppState & SSE broadcast hub
│       ├── vault.rs                # PostgreSQL pool, schema keeper, cache invalidation
│       ├── bouncer.rs              # JWT HS256 auth extractors
│       ├── switches.rs             # Kill switches & maintenance middleware
│       ├── velvet_rope.rs          # Sliding-window rate limiter & ClientIp extractor
│       ├── lantern.rs              # OpenSearch client
│       ├── stream_buddy.rs         # Aura/Streamtape client, SSRF guard, robotlink resolver
│       ├── courier.rs              # Pure-Rust Kafka producer/admin (krafka)
│       ├── owls.rs                 # Background Kafka workers & auto-refresh scheduler
│       ├── forager.rs              # 15m MongoDB sync worker & admin runtime handle
│       └── doors/
│           ├── mod.rs              # Router hub + /api/health
│           ├── welcome.rs          # Auth routes
│           ├── neighbors.rs        # Users, profiles, subscriptions, history, watch later
│           ├── chatter.rs          # Comments & replies
│           ├── mixtapes.rs         # Playlists
│           ├── cinema.rs           # Videos, feed, search, autocomplete, likes, views
│           ├── compass.rs          # Recommendations & Up Next suggestions
│           ├── whispers.rs         # Notifications & SSE stream
│           ├── studio.rs           # Creator dashboard, analytics, bulk actions
│           ├── treetop.rs          # Admin console, Forager controls, wipe-all
│           ├── gallery.rs          # Avatars, thumbnails, stream redirect
│           └── dock.rs             # Chunked, single remote, and batch uploads
└── frontend/
    ├── vite.config.ts              # Vite + /api proxy
    ├── static/favicon.ico          # Favicon & navbar logo
    └── src/
        ├── app.html / app.css      # Instrument Sans font & light/dark tokens
        ├── env.ts                  # PUBLIC_API_URL definition
        ├── lib/
        │   ├── postbox.ts          # API client + Bearer token fallback
        │   ├── resident.svelte.ts  # Signed-in user context state
        │   ├── gatekeeper.svelte.ts # 18+ consent context state
        │   ├── player.svelte.ts    # Persistent mini-player context state
        │   ├── avatar.ts           # Local DiceBear initial-face avatars
        │   ├── actions.ts          # Shared infiniteScroll action
        │   ├── postcards.ts        # Inline SVG fallback thumbnails
        │   └── components/         # MiniPlayerHost, StampFrame, UpNextRail, ChatterBox, SniffBar, ChimeBell, TinkerBench, PocketShelf, BundleCrate, VelvetCurtain, BookmarkPin, UI primitives
        └── routes/                 # Home, watch, search, shorts, subscriptions, history, watch-later, my-playlists, playlist/[id], notifications, profile, profile/[username], login, signup, upload, dashboard, analytics, admin
```

---

## Deployment Notes
- **Frontend (Cloudflare Workers):** Built with `@sveltejs/adapter-cloudflare` 10.x (Build Output API v1 at `.cloudflare/output/v1/`).
  - Root Directory: `frontend`
  - Build Command: `npm run build`
  - Deploy Command: `npx cf deploy --prebuilt`
  - Env vars: `NODE_VERSION=22.24.0`, `PUBLIC_API_URL` (set in Cloudflare Build variables)
  - Add your Cloudflare Worker URL to `FRONTEND_ORIGINS` on the backend.
- **Backend:** Render using [backend/Dockerfile](backend/Dockerfile) or native Rust (`cargo build --release --locked` → `./target/release/aurahub-backend`).
- **Kafka consumer groups:** Existing groups use `GroupProtocol::Classic` for compatibility (one-time KIP-1274 deprecation warning is expected).
