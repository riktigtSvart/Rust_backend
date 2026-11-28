use axum::{
    Json,
    Router,
    extract::{Path, State},
    http::StatusCode,
    routing::{get, patch},
};
use serde::{Deserialize, Serialize};
use sqlx::{SqlitePool, sqlite::SqliteConnectOptions};
use std::collections::HashMap;
use std::sync::Arc;
use tokio::sync::RwLock;

#[derive(Clone, Serialize)]
struct User {
    id: u64,
    name: String,
    active: bool,
}

#[derive(Deserialize)]
struct NewUser {
    name: String,
}

#[derive(Debug, Serialize, sqlx::FromRow)]
struct DbUser{
    id: i64,
    name: String,
    active: bool,
}

#[derive(Clone)]
struct AppState {
    store: Arc<RwLock<UserStore>>,
    db: SqlitePool,
}

struct UserStore {
    users: HashMap<u64, User>,
    next_id: u64,
}

impl UserStore {
    fn next_id(&mut self) -> Option<u64> {
        let current = self.next_id;
        let following = current.checked_add(1)?;

        self.next_id = following;

        Some(current)
    }
}

fn sample_users() -> Vec<User> {
    vec![
        User {
            id: 1,
            name: "Anna".to_string(),
            active: true,
        },
        User {
            id: 2,
            name: "Béla".to_string(),
            active: true,
        },
        User {
            id: 3,
            name: "Csaba".to_string(),
            active: false,
        },
    ]
}

fn users_to_map(users: Vec<User>) -> HashMap<u64, User> {
    users
        .into_iter()
        .map(|user| (user.id, user))
        .collect()
}

async fn health() -> &'static str {
    "Server is running!"
}

async fn list_users(
    State(state): State<AppState>,
) -> Json<Vec<User>> {
    let store = state.store.read().await;
    let mut result: Vec<User> = store
            .users
            .values()
            .cloned()
            .collect();
    result.sort_by_key(|user| user.id);
    Json(result)
}

async fn list_db_users(
    State(state): State<AppState>,
) -> Result<Json<Vec<DbUser>>, StatusCode> {
    let result = sqlx::query_as::<_, DbUser>(
        "SELECT id, name, active FROM users ORDER BY id"
    )
        .fetch_all(&state.db)
        .await
        .map_err(|_| StatusCode::INTERNAL_SERVER_ERROR)?;

    Ok(Json(result))
}

async fn get_user(
    State(state): State<AppState>,
    Path(id): Path<u64>,
) -> Result<Json<User>, StatusCode> {
    let store = state.store.read().await;

    store
        .users
        .get(&id)
        .cloned()
        .map(Json)
        .ok_or(StatusCode::NOT_FOUND)
}

async fn get_db_user(
    State(state): State<AppState>,
    Path(id): Path<i64>,
) -> Result<Json<DbUser>, StatusCode> {
    let result = sqlx::query_as::<_, DbUser>(
        "SELECT id, name, active FROM users WHERE id = ?"
    )
        .bind(id)
        .fetch_optional(&state.db)
        .await
        .map_err(|error| {
            eprintln!("Database Error: {:?}", error);
            StatusCode::INTERNAL_SERVER_ERROR
                 }
        )?;

    result
        .map(Json)
        .ok_or(StatusCode::NOT_FOUND)
}

async fn create_user(
    State(state): State<AppState>,
    Json(payload): Json<NewUser>,
) -> Result<(StatusCode, Json<User>), StatusCode> {
    let name = payload.name.trim();
    if name.is_empty() {
        return Err(StatusCode::BAD_REQUEST);
    }

    let mut store = state.store.write().await;

    let next_id = store
        .next_id()
        .ok_or(StatusCode::INTERNAL_SERVER_ERROR)?;

    let user = User {
        id : next_id,
        name : name.to_string(),
        active : true,
    };

    store.users.insert(next_id, user.clone());
    Ok((StatusCode::CREATED, Json(user)))
}

async fn create_db_user(
    State(state): State<AppState>,
    Json(payload): Json<NewUser>,
) -> Result<(StatusCode, Json<DbUser>), StatusCode> {
    let name = payload.name.trim();
    if name.is_empty() {
        return Err(StatusCode::BAD_REQUEST);
    }

    let result = sqlx::query(
        "INSERT INTO users (name) VALUES (?)"
    )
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
        active : true,
    };

    Ok((StatusCode::CREATED, Json(user)))
}

async fn deactivate_user(
    State(state): State<AppState>,
    Path(id): Path<u64>,
) -> Result<Json<User>, StatusCode> {

    let mut store = state.store.write().await;

    if let Some(user) = store.users.get_mut(&id) {
        user.active = false;
        return Ok(Json(user.clone()))
    }
    Err(StatusCode::NOT_FOUND)
}

async fn deactivate_db_user(
    State(state): State<AppState>,
    Path(id): Path<i64>,
) -> Result<Json<DbUser>, StatusCode> {
    let result = sqlx::query_as::<_, DbUser>(
        "UPDATE users SET active = 0 WHERE id = ? RETURNING id, name, active;"
    )
    .bind(id)
    .fetch_optional(&state.db)
    .await
    .map_err(|error| {
        eprintln!("Database Error: {:?}", error);
        StatusCode::INTERNAL_SERVER_ERROR
    })?;

    result
        .map(Json)
        .ok_or(StatusCode::NOT_FOUND)
}

async fn delete_user(
    State(state): State<AppState>,
    Path(id): Path<u64>,
) -> Result<StatusCode, StatusCode> {
    let mut store = state.store.write().await;

    let removed = store.users.remove(&id);

    match removed {
        Some(_) => Ok(StatusCode::NO_CONTENT),
        None => Err(StatusCode::NOT_FOUND),
    }
}

async fn delete_db_user(
    State(state): State<AppState>,
    Path(id): Path<i64>,
) -> Result<StatusCode, StatusCode> {
    let result = sqlx::query(
        "DELETE FROM users WHERE id = ?"
    )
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

    sqlx::query(
        r#"
        CREATE TABLE IF NOT EXISTS users (
            id INTEGER PRIMARY KEY AUTOINCREMENT,
            name TEXT NOT NULL,
            active INTEGER NOT NULL DEFAULT 1
        );
        "#
    )
        .execute(&pool)
        .await
        .expect("Failed to create users table");

    println!("SQLite users table ready!");

 /*   let name = "Dóra";

    sqlx::query("INSERT INTO users(name) VALUES (?)")
        .bind(name)
        .execute(&pool)
        .await
        .expect("Failed to create new user");

    println!("Dóra elmentve az adatbázisba");
*/
/*
    let users: Vec<DbUser> = sqlx::query_as(
        "SELECT id, name, active
     FROM users
     ORDER BY id"
    )
        .fetch_all(&pool)
        .await
        .expect("Failed to fetch users from db");

    for user in &users {
        println!("{:#?}", user);
    }
*/
    let store = UserStore {
        users: users_to_map(sample_users()),
        next_id: 4,
    };

    let state = AppState {
        store: Arc::new(RwLock::new(store)),
        db: pool.clone(),
    };

    let app = Router::new()
        .route("/health", get(health))
        .route("/users", get(list_db_users).post(create_db_user))
        .route("/users/{id}", get(get_db_user).delete(delete_db_user))
        .route("/db/users/{id}", get(get_db_user).delete(delete_db_user))
        .route("/users/{id}/deactivate", patch(deactivate_db_user))
        .route("/db/users", get(list_db_users).post(create_db_user))
        .route("/db/users/{id}/deactivate", patch(deactivate_db_user))
        .with_state(state);

    let listener = tokio::net::TcpListener::bind(
        "127.0.0.1:3001"
    )
    .await
    .unwrap();

    println!("Server running on port 3001");

    axum::serve(listener, app).await.unwrap();
}
