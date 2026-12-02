ALTER TABLE matches ADD COLUMN collection_only INTEGER NOT NULL DEFAULT 0 CHECK(collection_only IN (0,1));
PRAGMA user_version=7;
