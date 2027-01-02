use huxflux_kernel::{AgentId, PullId, Result};
use rusqlite::{Connection, OptionalExtension};

use crate::pulls_news::PullNews;

pub(crate) fn pull_news(connection: &Connection) -> Result<PullNews> {
    let sql = "SELECT choices FROM pulls_news_choices";
    let saved: Option<String> = connection.prepare_cached(sql)?.query_row([], |row| row.get(0)).optional()?;
    Ok(saved.map(|saved| serde_json::from_str(&saved)).transpose()?.unwrap_or_default())
}

pub(crate) fn save_pull_news(connection: &Connection, choices: &PullNews) -> Result<()> {
    let sql = "INSERT OR REPLACE INTO pulls_news_choices (id, choices) VALUES (1, ?1)";
    connection.execute(sql, [serde_json::to_string(choices)?])?;
    Ok(())
}

pub(crate) fn add_not_told(connection: &Connection, pull: PullId, agent: AgentId, news: &str) -> Result<()> {
    let sql = "INSERT OR IGNORE INTO pulls_not_told (pull, agent, news) VALUES (?1, ?2, ?3)";
    connection.execute(sql, [&pull.to_string(), &agent.to_string(), news])?;
    Ok(())
}

pub(crate) fn is_not_told(connection: &Connection, pull: PullId, agent: AgentId, news: &str) -> Result<bool> {
    let sql = "SELECT 1 FROM pulls_not_told WHERE pull = ?1 AND agent = ?2 AND news = ?3";
    Ok(connection.prepare_cached(sql)?.exists([&pull.to_string(), &agent.to_string(), news])?)
}
