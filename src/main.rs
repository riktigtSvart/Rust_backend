use axum::{
    Json, Router,
    extract::{Path, State},
    http::StatusCode,
    routing::{get, patch},
};
use serde::{Deserialize, Serialize};
use sqlx::{SqlitePool, sqlite::SqliteConnectOptions};
use sqlx::migrate::Migrator;

#[derive(Deserialize)]
struct NewUser {
    name: String,
}

#[derive(Debug, Serialize, sqlx::FromRow)]
struct DbUser {
    id: i64,
    name: String,
    active: bool,
    email: Option<String>,
}

#[derive(Clone)]
struct AppState {
    db: SqlitePool,
}

async fn health() -> &'static str {
    "Server is running!"
}

async fn list_db_users(State(state): State<AppState>) -> Result<Json<Vec<DbUser>>, StatusCode> {
    let result = sqlx::query_as::<_, DbUser>(
        "SELECT id, name, active, email FROM users ORDER BY id"
    )
        .fetch_all(&state.db)
        .await
        .map_err(|_| StatusCode::INTERNAL_SERVER_ERROR)?;

    Ok(Json(result))
}

async fn get_db_user(
    State(state): State<AppState>,
    Path(id): Path<i64>,
) -> Result<Json<DbUser>, StatusCode> {
    let result = sqlx::query_as::<_, DbUser>(
        "SELECT id, name, active, email FROM users WHERE id = ?"
    )
        .bind(id)
        .fetch_optional(&state.db)
        .await
        .map_err(|error| {
            eprintln!("Database Error: {:?}", error);
            StatusCode::INTERNAL_SERVER_ERROR
        })?;

    result.map(Json).ok_or(StatusCode::NOT_FOUND)
}

async fn deactivate_db_user(
    State(state): State<AppState>,
    Path(id): Path<i64>,
) -> Result<Json<DbUser>, StatusCode> {
    let result = sqlx::query_as::<_, DbUser>(
        "UPDATE users SET active = 0 WHERE id = ? RETURNING id, name, active, email;",
    )
        .bind(id)
        .fetch_optional(&state.db)
        .await
        .map_err(|error| {
            eprintln!("Database Error: {:?}", error);
            StatusCode::INTERNAL_SERVER_ERROR
        })?;

    result.map(Json).ok_or(StatusCode::NOT_FOUND)
}

async fn create_db_user(
    State(state): State<AppState>,
    Json(payload): Json<NewUser>,
) -> Result<(StatusCode, Json<DbUser>), StatusCode> {
    let name = payload.name.trim();
    if name.is_empty() {
        return Err(StatusCode::BAD_REQUEST);
    }

    let result = sqlx::query("INSERT INTO users (name) VALUES (?)")
        .bind(name)
        .execute(&state.db)
        .await
        .map_err(|error| {
            eprintln!("Database Error: {:?}", error);
            StatusCode::INTERNAL_SERVER_ERROR
        })?;

    let id = result.last_insert_rowid();

    let user = DbUser {
        id,
        name: name.to_string(),
        active: true,
        email: None,
    };

    Ok((StatusCode::CREATED, Json(user)))
}

async fn delete_db_user(
    State(state): State<AppState>,
    Path(id): Path<i64>,
) -> Result<StatusCode, StatusCode> {
    let result = sqlx::query("DELETE FROM users WHERE id = ?")
        .bind(id)
        .execute(&state.db)
        .await
        .map_err(|error| {
            eprintln!("Database Error: {:?}", error);
            StatusCode::INTERNAL_SERVER_ERROR
        })?;

    if result.rows_affected() == 0 {
        return Err(StatusCode::NOT_FOUND);
    }

    Ok(StatusCode::NO_CONTENT)
}

#[tokio::main]
async fn main() {
    let options = SqliteConnectOptions::new()
        .filename("users.db")
        .create_if_missing(true);

    let pool = SqlitePool::connect_with(options)
        .await
        .expect("Failed to connect to the database");

    let migrator = Migrator::new(
        std::path::Path::new("./migrations")
    )
        .await
        .expect("Failed to create a Migrator");

    migrator
        .run(&pool)
        .await
        .expect("Failed to run the database migrations");

    println!("SQLite migrations completed");

     let state = AppState { db: pool.clone() };

    let app = Router::new()
        .route("/health", get(health))
        .route("/users", get(list_db_users).post(create_db_user))
        .route("/users/{id}", get(get_db_user).delete(delete_db_user))
         .route("/users/{id}/deactivate", patch(deactivate_db_user))
        .with_state(state);

    let listener = tokio::net::TcpListener::bind("127.0.0.1:3001")
        .await
        .unwrap();

    println!("Server running on port 3001");

    axum::serve(listener, app).await.unwrap();
}
