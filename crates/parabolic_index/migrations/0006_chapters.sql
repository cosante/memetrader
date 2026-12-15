-- Chapters (plan #11): builder communities (Superteam chapters first).
-- A chapter is registered by the operator with its lead's wallet; devs
-- join by signing, the lead endorses by signing, and the lead picks one
-- member launch per week for Launch Friday by signing. Every row keeps
-- the signature that proves it. Nothing here moves money.
CREATE TABLE parabolic.chapters (
    slug         TEXT PRIMARY KEY CHECK (slug ~ '^[a-z0-9][a-z0-9-]{1,31}$'),
    name         TEXT NOT NULL,
    lead_wallet  TEXT NOT NULL,
    -- The chapter's pool wallet (launch ecosystem treasury). NULL until the
    -- chapter confirms a real treasury; the pool balance is then read from
    -- launches whose PoolInitialized named this treasury.
    pool_wallet  TEXT,
    created_at   TIMESTAMPTZ NOT NULL DEFAULT now()
);

-- One chapter per dev, so the chapter pool share and the leaderboard
-- never count a launch twice.
CREATE TABLE parabolic.chapter_members (
    dev                 TEXT PRIMARY KEY,
    chapter             TEXT NOT NULL REFERENCES parabolic.chapters (slug),
    joined_at           BIGINT NOT NULL,
    join_signature      TEXT NOT NULL UNIQUE,
    endorsed_at         BIGINT,
    endorse_signature   TEXT UNIQUE
);
CREATE INDEX chapter_members_chapter ON parabolic.chapter_members (chapter);

-- One curated slot per chapter per Friday (UTC date of the launch).
CREATE TABLE parabolic.launch_fridays (
    chapter      TEXT NOT NULL REFERENCES parabolic.chapters (slug),
    friday       DATE NOT NULL CHECK (extract(isodow FROM friday) = 5),
    schedule_id  BIGINT NOT NULL REFERENCES parabolic.launch_schedules (id),
    signature    TEXT NOT NULL UNIQUE,
    picked_at    TIMESTAMPTZ NOT NULL DEFAULT now(),
    PRIMARY KEY (chapter, friday)
);
