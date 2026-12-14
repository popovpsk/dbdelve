//! What a profile connects to: the engine whose SQL it speaks and whose
//! built-in driver carries it there.

use super::spec::{Abilities, SessionTimeZone};
use super::{
    DbError, Engine, Fields, Property, RelationKind, SchemaExport, ServerConfig, Syntax,
    clickhouse, mssql, postgres, redis,
};

/// The levels the connections tree draws under a connection, from what the
/// target's catalog holds.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Levels {
    /// No databases to switch between: the schemas, or the objects, sit
    /// directly under the connection.
    Flat,
    /// The catalog lists every database as a schema, so each schema row is a
    /// database.
    DatabaseIsSchema,
    /// A database, then the schemas of that database under it.
    DatabaseThenSchema,
    /// A database whose one schema is the database itself, so the one row is
    /// the database and holds its objects.
    DatabaseHoldsObjects,
}

impl Levels {
    /// Whether the databases of the server other than the connection's own
    /// are rows of the tree, each opened over a session of its own. Where the
    /// catalog lists them as schemas it already holds them.
    pub fn lists_other_databases(self) -> bool {
        matches!(self, Self::DatabaseThenSchema | Self::DatabaseHoldsObjects)
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Target {
    pub engine: Engine,
}

impl Target {
    pub fn built_in(engine: Engine) -> Self {
        Self { engine }
    }

    /// Whether `self`, a tile, is the one `current` was picked under.
    pub fn is_tile_of(self, current: Self) -> bool {
        current == self
    }

    /// What a profile can be started for: every engine DBDelve has a driver for.
    pub fn tiles() -> impl Iterator<Item = Self> {
        Engine::ALL.into_iter().map(Self::built_in)
    }

    pub fn abilities(self) -> Abilities {
        self.engine.spec().abilities
    }

    /// Which fields make a profile for this target.
    pub fn fields(self) -> Fields {
        self.engine.fields()
    }

    /// Whether a profile can name a connection service file's section.
    pub fn takes_service(self) -> bool {
        self.engine.takes_service()
    }

    /// Whether a profile can present a client certificate in its TLS
    /// handshake: only where `tls::connector` builds the rustls config.
    pub fn takes_client_certificate(self) -> bool {
        self.engine == Engine::Postgres
    }

    /// Whether a profile can have a command print its password at each login.
    pub fn takes_password_command(self) -> bool {
        matches!(
            self.engine,
            Engine::Postgres | Engine::SqlServer | Engine::Redis | Engine::ClickHouse
        )
    }

    /// A proxy forwards to a server's host and port: a file has none.
    pub fn takes_proxy(self) -> bool {
        matches!(self.fields(), super::Fields::Server)
    }

    /// Whether a profile can carry a startup script.
    pub fn takes_startup_script(self) -> bool {
        self.engine.spec().takes_startup_script
    }

    /// Whether a profile can keep its sessions alive with a ping.
    pub fn keeps_alive(self) -> bool {
        self.engine.spec().keeps_alive
    }

    /// The driver properties a profile can set.
    pub fn driver_properties(self) -> &'static [Property] {
        self.engine.spec().driver_properties
    }

    /// Whether a profile can carry a session time zone.
    pub fn takes_time_zone(self) -> bool {
        self.engine.spec().sql.session_time_zone != SessionTimeZone::None
    }

    /// Whether a profile's SSH tunnel may end at a Unix socket on the SSH host,
    /// opened as another OS user: a Host starting with `/` is its directory.
    pub fn reaches_socket_over_ssh(self) -> bool {
        self.engine == Engine::Postgres
    }

    /// Why `server`'s SSH settings cannot reach where they point, if they
    /// cannot: the refusal the connection itself would give.
    pub fn ssh_socket_error(self, server: &ServerConfig) -> Option<String> {
        if !self.reaches_socket_over_ssh() {
            return None;
        }
        postgres::ssh_socket_error(server)
    }

    pub fn logo(self) -> &'static str {
        self.engine.logo()
    }

    pub fn label(self) -> String {
        self.engine.label().to_string()
    }

    /// Whether a grid's cells and rows may be written back at all, which a
    /// target in the read-only tier never is.
    pub fn edits_rows(self) -> bool {
        self.abilities().edits
    }

    /// Whether a grid's binary cells are written back, as bytes in the
    /// engine's own literal ([`Engine::binary_literal`]).
    pub fn edits_bytes(self) -> bool {
        self.edits_rows() && self.engine.spec().sql.binary_literal.is_some()
    }

    /// Why no grid's rows are written back on this target, when none are,
    /// said when an edit is asked of one anyway.
    pub fn unwritable(self) -> Option<String> {
        (!self.edits_rows()).then(|| format!("{} rows are read-only here.", self.label()))
    }

    /// Whether a query tab's edits are shown in the review dialog an object
    /// tab's are, rather than appended to its buffer, because what runs is
    /// not the text alone.
    pub fn reviews_query_edits(self) -> bool {
        self.engine.reviews_query_edits()
    }

    /// Whether a relation's rows can be edited on this target at all, which
    /// is where a view has an edit mode to choose.
    pub fn edits_relations(self) -> bool {
        self.edits_rows()
    }

    /// Whether a query tab's Apply is shown in the review dialog, as an object
    /// tab's is, rather than appended to its buffer: where what runs is not the
    /// text alone, because of a guard ([`Self::reviews_query_edits`]) or because
    /// the apply is verified (the rows re-read and the writes counted,
    /// [`Self::verifies_applies`]).
    pub fn reviews_query_apply(self) -> bool {
        self.reviews_query_edits() || (self.row_edits() && self.verifies_applies())
    }

    /// Whether an edit sent to this target leaves the grid and the draft where
    /// they are until the server answers: the transactional engines
    /// ([`Self::row_edits`]), whose failure rolls the draft back.
    pub fn keeps_edits(self) -> bool {
        self.row_edits()
    }

    /// Whether this target is one of the transactional SQL engines dbdelve
    /// drives itself: speaking SQL that edits rows and names a row by its key
    /// in the statement text.
    pub fn row_edits(self) -> bool {
        self.engine.syntax() == Syntax::Sql && self.edits_relations() && !self.reviews_query_edits()
    }

    /// Whether an edit of this target's rows is applied through
    /// `Connection::apply_verified`.
    pub fn verifies_applies(self) -> bool {
        self.engine.verifies_applies() && self.edits_rows()
    }

    /// What the review of a generated write says beyond its statements.
    pub fn review_notes(self, sql: &str) -> Vec<String> {
        self.engine.review_notes(sql)
    }

    /// Whether a query tab's grid takes a deleted row, as a relation's preview
    /// does, shown for review before it runs and never written into the
    /// buffer.
    pub fn edits_query_rows(self) -> bool {
        self.edits_rows()
            && match self.engine.syntax() {
                Syntax::Redis => true,
                Syntax::Sql => self.reviews_query_edits(),
            }
    }

    /// Whether New row may insert into a relation of `kind`.
    pub fn takes_inserts(self, kind: RelationKind) -> bool {
        self.abilities().takes_inserts(kind)
    }

    /// Whether Import Rows may insert a file's rows into a relation of
    /// `kind`: where New row may, on a target that takes imports at all.
    pub fn takes_imports(self, kind: RelationKind) -> bool {
        self.abilities().imports && self.takes_inserts(kind)
    }

    /// Whether a relation has a definition [`super::Connection::ddl`] can
    /// write out.
    pub fn copies_ddl(self) -> bool {
        self.abilities().copies_ddl
    }

    /// Whether a schema exports as one file of SQL, and how its DDL names its
    /// tables and replay their foreign keys (see [`SchemaExport`]).
    pub fn exports_schema(self) -> Option<SchemaExport> {
        self.abilities().exports_schema
    }

    /// Whether one server holds several databases a profile can be moved
    /// between, which [`super::Connection::databases`] lists.
    pub fn switches_database(self) -> bool {
        self.abilities().switches_database
    }

    /// Whether a profile picks the schema unqualified names resolve in.
    pub fn picks_schema(self) -> bool {
        self.abilities().picks_schema
    }

    /// Whether the catalog holds one database's objects, so naming an object
    /// takes its database as well as its schema.
    pub fn catalog_is_per_database(self) -> bool {
        let abilities = self.abilities();
        abilities.switches_database && !abilities.catalog_lists_databases
    }

    /// Whether the catalog lists every database on the server, each as a
    /// schema.
    pub fn catalog_lists_databases(self) -> bool {
        self.abilities().catalog_lists_databases
    }

    /// The levels the connections tree draws under a connection of this
    /// target, one pure function of its abilities.
    pub fn levels(self) -> Levels {
        let abilities = self.abilities();
        match (
            abilities.switches_database,
            abilities.catalog_lists_databases,
            abilities.one_schema_per_database,
        ) {
            (false, ..) => Levels::Flat,
            (true, true, _) => Levels::DatabaseIsSchema,
            (true, false, true) => Levels::DatabaseHoldsObjects,
            (true, false, false) => Levels::DatabaseThenSchema,
        }
    }

    /// Whether a schema can be drawn as an ER diagram, through
    /// [`super::Connection::schema_graph`].
    pub fn draws_diagrams(self) -> bool {
        self.abilities().draws_diagrams
    }
}

/// Whether `error` is the user's Cancel landing, in the words each engine's
/// stop comes back in, rather than anything else that ended the statement while
/// the cancel was on its way.
pub fn is_cancel(target: Target, error: &DbError) -> bool {
    let message = error.message.as_str();
    match target.engine {
        Engine::Postgres => message == "canceling statement due to user request",
        Engine::Sqlite => message == "interrupted",
        Engine::SqlServer => message.starts_with(mssql::CANCELLED),
        Engine::Redis => message == redis::CANCELLED,
        Engine::ClickHouse => message == clickhouse::CANCELLED,
    }
}

/// What a Cancel took beyond the statement it stopped, which the user has to
/// be told even where the rows it had are kept.
pub fn cancel_cost(
    target: Target,
    error: &DbError,
    reads: bool,
    statement: &str,
) -> Option<String> {
    match target.engine {
        Engine::ClickHouse
            if crate::sql::mutation_as_dml(target.engine.spec(), statement).is_some() =>
        {
            Some("The mutation keeps running in the background; KILL MUTATION stops it.".into())
        }
        Engine::SqlServer => Some(error.message.clone()),
        Engine::Postgres => Some(
            "A cancel aborts the transaction it lands in: if one was open, it refuses every \
             statement until a ROLLBACK."
                .into(),
        ),
        Engine::Sqlite if !reads => Some(
            "If the statement was inside a transaction, SQLite rolled the whole transaction \
             back."
                .into(),
        ),
        // Redis has no way to stop a command short of ending its session.
        Engine::Redis => Some(
            "A cancel closes the session it lands on: a MULTI or WATCH it held is gone, and the \
             next command opens a new one."
                .into(),
        ),
        Engine::ClickHouse if !reads => Some(
            "ClickHouse has no transaction to roll back: what the statement had already written \
             stays."
                .into(),
        ),
        Engine::ClickHouse | Engine::Sqlite => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_proxy_is_offered_wherever_a_host_and_port_are_forwarded() {
        for engine in [
            Engine::Postgres,
            Engine::SqlServer,
            Engine::ClickHouse,
            Engine::Redis,
        ] {
            assert!(Target::built_in(engine).takes_proxy(), "{engine:?}");
        }
        assert!(!Target::built_in(Engine::Sqlite).takes_proxy());
    }

    #[test]
    fn bytes_are_written_back_only_through_a_driver_that_spells_them() {
        let writes = [Engine::Postgres, Engine::Sqlite, Engine::SqlServer];
        for engine in Engine::ALL {
            let built_in = Target::built_in(engine).edits_bytes();
            assert_eq!(built_in, writes.contains(&engine), "{engine:?}");
        }
    }

    #[test]
    fn a_query_tabs_apply_is_reviewed_where_its_rows_are_guarded_or_verified() {
        for engine in Engine::ALL {
            let target = Target::built_in(engine);
            assert_eq!(
                target.reviews_query_apply(),
                target.reviews_query_edits() || (target.row_edits() && target.verifies_applies()),
                "{engine:?}"
            );
        }
        // Verified, so its edits are reviewed; and guarded, so ClickHouse's are.
        assert!(Target::built_in(Engine::Sqlite).reviews_query_apply());
        assert!(Target::built_in(Engine::ClickHouse).reviews_query_apply());
        // Neither: its query-tab edits stay appended to the buffer.
        assert!(!Target::built_in(Engine::Redis).reviews_query_apply());
    }

    #[test]
    fn only_transactional_sql_targets_offer_row_mode() {
        for engine in Engine::ALL {
            assert_eq!(
                Target::built_in(engine).row_edits(),
                matches!(
                    engine,
                    Engine::Postgres | Engine::Sqlite | Engine::SqlServer
                ),
                "{engine:?}"
            );
        }
    }

    #[test]
    fn every_target_that_edits_rows_edits_relations() {
        for engine in Engine::ALL {
            let target = Target::built_in(engine);
            assert_eq!(target.edits_relations(), target.edits_rows(), "{engine:?}");
        }
    }

    #[test]
    fn transactional_engines_keep_and_verify_their_edits() {
        for engine in Engine::ALL {
            let target = Target::built_in(engine);
            assert!(
                !target.keeps_edits() || target.verifies_applies(),
                "{engine:?}"
            );
            assert_eq!(
                target.keeps_edits(),
                matches!(
                    engine,
                    Engine::Postgres | Engine::Sqlite | Engine::SqlServer
                ),
                "{engine:?}"
            );
        }
    }

    #[test]
    fn keep_alive_is_offered_where_a_session_stays_open() {
        for engine in Engine::ALL {
            assert_eq!(
                Target::built_in(engine).keeps_alive(),
                matches!(engine, Engine::Postgres | Engine::SqlServer | Engine::Redis),
                "{engine:?}"
            );
        }
    }

    #[test]
    fn only_postgres_reaches_a_socket_over_ssh() {
        for engine in Engine::ALL {
            assert_eq!(
                Target::built_in(engine).reaches_socket_over_ssh(),
                engine == Engine::Postgres,
                "{engine:?}"
            );
        }
    }

    #[test]
    fn only_a_server_login_takes_a_password_command() {
        let taking: Vec<_> = Engine::ALL
            .into_iter()
            .filter(|&engine| Target::built_in(engine).takes_password_command())
            .collect();
        assert_eq!(
            taking,
            [
                Engine::Postgres,
                Engine::ClickHouse,
                Engine::SqlServer,
                Engine::Redis,
            ]
        );
    }

    #[test]
    fn each_target_has_the_levels_its_abilities_give() {
        for engine in Engine::ALL {
            let levels = match engine {
                Engine::Postgres | Engine::SqlServer => Levels::DatabaseThenSchema,
                Engine::ClickHouse => Levels::DatabaseIsSchema,
                Engine::Redis => Levels::DatabaseHoldsObjects,
                Engine::Sqlite => Levels::Flat,
            };
            assert_eq!(Target::built_in(engine).levels(), levels, "{engine:?}");
        }
    }
}
