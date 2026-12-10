ALTER TABLE annotation_tags ADD COLUMN color TEXT CHECK (
    color IS NULL OR color IN ('red', 'orange', 'yellow', 'green', 'cyan', 'blue', 'purple', 'pink')
);
