-- Anki can register unused tags and attach browser settings to them.
CREATE TABLE anki_package_tags (
    package TEXT NOT NULL REFERENCES anki_source_packages(package),
    name TEXT NOT NULL,
    usn INTEGER,
    collapsed INTEGER CHECK (collapsed IN (0, 1)),
    config BLOB,
    PRIMARY KEY (package, name)
) STRICT;
