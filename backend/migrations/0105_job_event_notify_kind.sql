CREATE OR REPLACE FUNCTION public.notify_job_events() RETURNS trigger
    LANGUAGE plpgsql
    SET search_path = pg_catalog
AS $$
BEGIN
    PERFORM pg_notify('neondojo_job_events', job_id::text || ':' || event)
    FROM (SELECT DISTINCT job_id, event FROM inserted_job_events) AS jobs;
    RETURN NULL;
END;
$$;
