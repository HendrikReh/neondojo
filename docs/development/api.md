# API reference

The native desktop app calls the typed Rust backend in process through [BackendFacade](https://github.com/HendrikReh/neondojo/tree/main/backend/src/facade). The backend owns the active SQLite file and its background workers. See [storage and library selection](architecture.md#storage-migration) and [verification](testing.md#sqlite-tests).

The [archived HTTP API reference](https://github.com/HendrikReh/neondojo/blob/01418171/docs/development/api.md) and its [OpenAPI schema](https://github.com/HendrikReh/neondojo/blob/01418171/docs/openapi.json) document the PostgreSQL edition for maintainers of older integrations.
