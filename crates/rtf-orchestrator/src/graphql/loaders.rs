//! Shared helpers for writing DataLoaders that batch the DB lookups behind relation fields so that
//! resolving a list runs a fixed number of queries.
use crate::{
    conn,
    db::{self, Queryable, StatusTracked, StatusUpdate},
};
use async_graphql::{
    Context, Result,
    dataloader::{DataLoader, Loader},
};
use std::{collections::HashMap, hash::Hash, marker::PhantomData, sync::Arc};

pub type LoadError = Arc<db::Error>;
pub type LoadResult<K, V> = std::result::Result<HashMap<K, V>, LoadError>;

pub async fn load_one<L, K>(ctx: &Context<'_>, key: K) -> Result<Option<L::Value>>
where
    L: Loader<K, Error = LoadError>,
    K: Send + Sync + Hash + Eq + Clone + 'static,
{
    Ok(ctx.data::<DataLoader<L>>()?.load_one(key).await?)
}

pub struct ById<T>(PhantomData<fn() -> T>);

impl<T> ById<T> {
    pub fn new() -> Self {
        Self(PhantomData)
    }
}

impl<T: Queryable + Clone + 'static> Loader<i32> for ById<T> {
    type Value = T;
    type Error = LoadError;

    async fn load(&self, ids: &[i32]) -> LoadResult<i32, T> {
        Ok(T::get_by_ids(ids, conn!()).await?)
    }
}

pub struct Status<T>(PhantomData<fn() -> T>);

impl<T> Status<T> {
    pub fn new() -> Self {
        Self(PhantomData)
    }
}

impl<T: StatusTracked + 'static> Loader<i32> for Status<T> {
    type Value = StatusUpdate;
    type Error = LoadError;

    async fn load(&self, ids: &[i32]) -> LoadResult<i32, StatusUpdate> {
        Ok(T::current_statuses(ids, conn!()).await?)
    }
}

pub struct StatusAll<T>(PhantomData<fn() -> T>);

impl<T> StatusAll<T> {
    pub fn new() -> Self {
        Self(PhantomData)
    }
}

impl<T: StatusTracked + 'static> Loader<i32> for StatusAll<T> {
    type Value = Vec<StatusUpdate>;
    type Error = LoadError;

    async fn load(&self, ids: &[i32]) -> LoadResult<i32, Vec<StatusUpdate>> {
        Ok(T::status_histories(ids, conn!()).await?)
    }
}
