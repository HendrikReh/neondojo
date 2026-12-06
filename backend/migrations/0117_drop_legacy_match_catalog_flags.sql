-- Drop legacy uncataloged-match backfill flags, their partial indexes,
-- and their references in matches_collection_source.
DROP INDEX IF EXISTS public.matches_pending_browse_catalogs;
DROP INDEX IF EXISTS public.matches_pending_imported_catalog;
DROP INDEX IF EXISTS public.matches_pending_source_metadata;

ALTER TABLE public.matches DROP CONSTRAINT matches_collection_source;
ALTER TABLE public.matches ADD CONSTRAINT matches_collection_source CHECK (
    (collection_only = (database_id = '00000000-0000-0000-0000-000000000002'::uuid))
    AND ((NOT collection_only) OR (
        (source_match_id IS NOT NULL)
        AND (source_match_no > 0)
        AND (source_database_id IS NOT NULL)
        AND (source_database_name IS NOT NULL)
        AND (octet_length(original) = 0)
        AND (octet_length(sgf) = 0)
    ))
);

ALTER TABLE public.matches
    DROP COLUMN moves_cataloged,
    DROP COLUMN games_cataloged,
    DROP COLUMN imported_analysis_loaded,
    DROP COLUMN source_metadata_loaded,
    DROP COLUMN native_match_context_pending;
