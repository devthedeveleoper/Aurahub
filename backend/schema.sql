-- Ensure PostgreSQL enum types exist idempotently
DO $$ BEGIN CREATE TYPE video_visibility AS ENUM ('public', 'unlisted', 'private'); EXCEPTION WHEN duplicate_object THEN NULL; END $$;
DO $$ BEGIN CREATE TYPE streamtape_status AS ENUM ('active', 'dead', 'pending'); EXCEPTION WHEN duplicate_object THEN NULL; END $$;
DO $$ BEGIN CREATE TYPE notification_type AS ENUM ('like', 'comment', 'reply', 'new_video'); EXCEPTION WHEN duplicate_object THEN NULL; END $$;
DO $$ BEGIN CREATE TYPE interaction_type AS ENUM ('view', 'like'); EXCEPTION WHEN duplicate_object THEN NULL; END $$;

CREATE TABLE IF NOT EXISTS users (
    id UUID PRIMARY KEY DEFAULT gen_random_uuid(),
    email VARCHAR(255) UNIQUE NOT NULL,
    password VARCHAR(255) NOT NULL,
    username VARCHAR(100) UNIQUE NOT NULL,
    avatar TEXT,
    banner TEXT,
    bio TEXT,
    show_adult_content BOOLEAN DEFAULT FALSE,
    is_admin BOOLEAN DEFAULT FALSE,
    created_at TIMESTAMP WITH TIME ZONE DEFAULT CURRENT_TIMESTAMP,
    updated_at TIMESTAMP WITH TIME ZONE DEFAULT CURRENT_TIMESTAMP
);

CREATE TABLE IF NOT EXISTS subscriptions (
    subscriber_id UUID REFERENCES users(id) ON DELETE CASCADE,
    subscribed_to_id UUID REFERENCES users(id) ON DELETE CASCADE,
    created_at TIMESTAMP WITH TIME ZONE DEFAULT CURRENT_TIMESTAMP,
    PRIMARY KEY (subscriber_id, subscribed_to_id)
);

CREATE TABLE IF NOT EXISTS videos (
    id UUID PRIMARY KEY DEFAULT gen_random_uuid(),
    title VARCHAR(255) NOT NULL,
    description TEXT DEFAULT '',
    file_id VARCHAR(255) UNIQUE NOT NULL,
    thumbnail_url TEXT,
    category VARCHAR(100) DEFAULT 'Other',
    tags TEXT[],
    visibility video_visibility DEFAULT 'public',
    uploader_id UUID REFERENCES users(id) ON DELETE CASCADE NOT NULL,
    is_short BOOLEAN DEFAULT FALSE,
    views INTEGER DEFAULT 0,
    streamtape_url TEXT,
    last_refreshed_at TIMESTAMP WITH TIME ZONE DEFAULT CURRENT_TIMESTAMP,
    pending_remote_upload_id VARCHAR(255),
    streamtape_status streamtape_status DEFAULT 'active',
    clone_attempts INTEGER DEFAULT 0,
    source VARCHAR(32) NOT NULL DEFAULT 'user',
    created_at TIMESTAMP WITH TIME ZONE DEFAULT CURRENT_TIMESTAMP,
    updated_at TIMESTAMP WITH TIME ZONE DEFAULT CURRENT_TIMESTAMP
);

CREATE TABLE IF NOT EXISTS comments (
    id UUID PRIMARY KEY DEFAULT gen_random_uuid(),
    text TEXT NOT NULL,
    author_id UUID REFERENCES users(id) ON DELETE CASCADE NOT NULL,
    video_id UUID REFERENCES videos(id) ON DELETE CASCADE NOT NULL,
    parent_comment_id UUID REFERENCES comments(id) ON DELETE CASCADE,
    created_at TIMESTAMP WITH TIME ZONE DEFAULT CURRENT_TIMESTAMP,
    updated_at TIMESTAMP WITH TIME ZONE DEFAULT CURRENT_TIMESTAMP
);

CREATE TABLE IF NOT EXISTS notifications (
    id UUID PRIMARY KEY DEFAULT gen_random_uuid(),
    recipient_id UUID REFERENCES users(id) ON DELETE CASCADE NOT NULL,
    sender_id UUID REFERENCES users(id) ON DELETE CASCADE NOT NULL,
    type notification_type NOT NULL,
    video_id UUID REFERENCES videos(id) ON DELETE CASCADE,
    comment_id UUID REFERENCES comments(id) ON DELETE CASCADE,
    is_read BOOLEAN DEFAULT FALSE,
    created_at TIMESTAMP WITH TIME ZONE DEFAULT CURRENT_TIMESTAMP,
    updated_at TIMESTAMP WITH TIME ZONE DEFAULT CURRENT_TIMESTAMP
);

CREATE TABLE IF NOT EXISTS playlists (
    id UUID PRIMARY KEY DEFAULT gen_random_uuid(),
    title VARCHAR(255) NOT NULL,
    description TEXT,
    owner_id UUID REFERENCES users(id) ON DELETE CASCADE NOT NULL,
    is_public BOOLEAN DEFAULT TRUE,
    created_at TIMESTAMP WITH TIME ZONE DEFAULT CURRENT_TIMESTAMP,
    updated_at TIMESTAMP WITH TIME ZONE DEFAULT CURRENT_TIMESTAMP
);

CREATE TABLE IF NOT EXISTS playlist_videos (
    playlist_id UUID REFERENCES playlists(id) ON DELETE CASCADE,
    video_id UUID REFERENCES videos(id) ON DELETE CASCADE,
    added_at TIMESTAMP WITH TIME ZONE DEFAULT CURRENT_TIMESTAMP,
    PRIMARY KEY (playlist_id, video_id)
);

CREATE TABLE IF NOT EXISTS user_activities (
    id UUID PRIMARY KEY DEFAULT gen_random_uuid(),
    user_id UUID REFERENCES users(id) ON DELETE CASCADE NOT NULL,
    video_id UUID REFERENCES videos(id) ON DELETE CASCADE NOT NULL,
    interaction_type interaction_type NOT NULL,
    created_at TIMESTAMP WITH TIME ZONE DEFAULT CURRENT_TIMESTAMP,
    updated_at TIMESTAMP WITH TIME ZONE DEFAULT CURRENT_TIMESTAMP,
    UNIQUE (user_id, video_id, interaction_type)
);

CREATE TABLE IF NOT EXISTS watch_history (
    user_id UUID REFERENCES users(id) ON DELETE CASCADE NOT NULL,
    video_id UUID REFERENCES videos(id) ON DELETE CASCADE NOT NULL,
    created_at TIMESTAMP WITH TIME ZONE DEFAULT CURRENT_TIMESTAMP,
    updated_at TIMESTAMP WITH TIME ZONE DEFAULT CURRENT_TIMESTAMP,
    PRIMARY KEY (user_id, video_id)
);

CREATE TABLE IF NOT EXISTS watch_later (
    user_id UUID REFERENCES users(id) ON DELETE CASCADE NOT NULL,
    video_id UUID REFERENCES videos(id) ON DELETE CASCADE NOT NULL,
    created_at TIMESTAMP WITH TIME ZONE DEFAULT CURRENT_TIMESTAMP,
    updated_at TIMESTAMP WITH TIME ZONE DEFAULT CURRENT_TIMESTAMP,
    PRIMARY KEY (user_id, video_id)
);

-- Performance Improvements
-- Enable pg_trgm for fast text search on ILIKE queries
CREATE EXTENSION IF NOT EXISTS pg_trgm;

-- Full-text search indexes for videos
ALTER TABLE videos ADD COLUMN IF NOT EXISTS search_vector tsvector GENERATED ALWAYS AS (
    setweight(to_tsvector('english', coalesce(title, '')), 'A') ||
    setweight(to_tsvector('english', coalesce(description, '')), 'B')
) STORED;

CREATE INDEX IF NOT EXISTS idx_videos_search_vector ON videos USING GIN (search_vector);
CREATE INDEX IF NOT EXISTS idx_videos_title_trgm ON videos USING GIN (title gin_trgm_ops);
CREATE INDEX IF NOT EXISTS idx_videos_description_trgm ON videos USING GIN (description gin_trgm_ops);

-- B-Tree indexes for common lookups and foreign keys
CREATE INDEX IF NOT EXISTS idx_videos_uploader_id ON videos(uploader_id);
CREATE INDEX IF NOT EXISTS idx_videos_created_at ON videos(created_at DESC);
CREATE INDEX IF NOT EXISTS idx_videos_visibility ON videos(visibility);
CREATE INDEX IF NOT EXISTS idx_comments_video_id ON comments(video_id);
CREATE INDEX IF NOT EXISTS idx_comments_parent_id ON comments(parent_comment_id);
CREATE INDEX IF NOT EXISTS idx_notifications_recipient_id ON notifications(recipient_id);
CREATE INDEX IF NOT EXISTS idx_watch_history_updated_at ON watch_history(updated_at DESC);
CREATE INDEX IF NOT EXISTS idx_watch_later_created_at ON watch_later(created_at DESC);

-- Backward-compatibility column migrations
ALTER TABLE users ADD COLUMN IF NOT EXISTS show_adult_content BOOLEAN DEFAULT FALSE;
ALTER TABLE videos ADD COLUMN IF NOT EXISTS is_adult BOOLEAN DEFAULT FALSE;
ALTER TABLE videos ADD COLUMN IF NOT EXISTS source VARCHAR(32) NOT NULL DEFAULT 'user';
CREATE INDEX IF NOT EXISTS idx_videos_source ON videos(source);
ALTER TABLE users ADD COLUMN IF NOT EXISTS is_admin BOOLEAN DEFAULT FALSE;

-- System settings & administrative kill switches
CREATE TABLE IF NOT EXISTS system_settings (
    key VARCHAR(64) PRIMARY KEY,
    value TEXT NOT NULL,
    updated_at TIMESTAMP WITH TIME ZONE DEFAULT CURRENT_TIMESTAMP,
    updated_by UUID REFERENCES users(id) ON DELETE SET NULL
);

INSERT INTO system_settings (key, value) VALUES
    ('maintenance_mode', 'false'),
    ('freeze_uploads', 'false'),
    ('freeze_registration', 'false'),
    ('freeze_comments', 'false'),
    ('freeze_streaming', 'false')
ON CONFLICT (key) DO NOTHING;

-- TMDB metadata cache and video/playlist enrichment links
CREATE TABLE IF NOT EXISTS tmdb_metadata (
    tmdb_id INTEGER NOT NULL,
    media_type VARCHAR(16) NOT NULL,
    title TEXT NOT NULL,
    original_title TEXT,
    overview TEXT,
    poster_path TEXT,
    backdrop_path TEXT,
    release_date VARCHAR(32),
    vote_average DOUBLE PRECISION,
    vote_count INTEGER,
    runtime INTEGER,
    genres TEXT[],
    cast_json JSONB,
    fetched_at TIMESTAMP WITH TIME ZONE DEFAULT CURRENT_TIMESTAMP,
    PRIMARY KEY (tmdb_id, media_type)
);

ALTER TABLE videos ADD COLUMN IF NOT EXISTS tmdb_id INTEGER;
ALTER TABLE videos ADD COLUMN IF NOT EXISTS tmdb_media_type VARCHAR(16);
ALTER TABLE videos ADD COLUMN IF NOT EXISTS tmdb_season INTEGER;
ALTER TABLE videos ADD COLUMN IF NOT EXISTS tmdb_episode INTEGER;
ALTER TABLE videos ADD COLUMN IF NOT EXISTS tmdb_episode_title TEXT;
ALTER TABLE videos ADD COLUMN IF NOT EXISTS tmdb_status VARCHAR(16) NOT NULL DEFAULT 'pending';
ALTER TABLE videos ADD COLUMN IF NOT EXISTS tmdb_checked_at TIMESTAMP WITH TIME ZONE;
CREATE INDEX IF NOT EXISTS idx_videos_tmdb_status ON videos(tmdb_status);

ALTER TABLE playlists ADD COLUMN IF NOT EXISTS tmdb_id INTEGER;
ALTER TABLE playlists ADD COLUMN IF NOT EXISTS tmdb_media_type VARCHAR(16);
ALTER TABLE playlists ADD COLUMN IF NOT EXISTS tmdb_status VARCHAR(16) NOT NULL DEFAULT 'pending';
ALTER TABLE playlists ADD COLUMN IF NOT EXISTS tmdb_checked_at TIMESTAMP WITH TIME ZONE;
CREATE INDEX IF NOT EXISTS idx_playlists_tmdb_status ON playlists(tmdb_status);

