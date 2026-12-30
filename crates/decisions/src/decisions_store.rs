use huxflux_kernel::{ApiKey, Result};
use rusqlite::{Connection, OptionalExtension, params};

use crate::{decisions_decider::Access, decisions_model::Saved};

pub(crate) fn connection(connection: &Connection) -> Result<Option<Saved>> {
    let sql = "SELECT decider, address, key, model, sure_enough, problem FROM decisions_connection";
    let row = connection.query_row(sql, [], |row| {
        let access = (row.get::<_, Option<String>>(1)?, row.get::<_, Option<String>>(2)?, row.get(3)?);
        Ok((row.get(0)?, access, row.get(4)?, row.get(5)?))
    });
    let Some((decider, (address, key, model), sure_enough, problem)) = row.optional()? else {
        return Ok(None);
    };
    let access = Access {
        address: address.map(|text| text.parse()).transpose()?,
        key: key.map(ApiKey::try_from).transpose()?,
        model,
    };
    Ok(Some(Saved { decider, access, sure_enough, problem }))
}

pub(crate) fn save(connection: &Connection, saved: &Saved) -> Result<()> {
    let Saved { decider, access, sure_enough, problem } = saved;
    connection.execute(
        "INSERT OR REPLACE INTO decisions_connection
             (only_one, decider, address, key, model, sure_enough, problem)
         VALUES (1, ?1, ?2, ?3, ?4, ?5, ?6)",
        params![
            decider,
            access.address.as_ref().map(ToString::to_string),
            access.key.as_ref().map(ApiKey::reveal),
            access.model,
            sure_enough,
            problem
        ],
    )?;
    Ok(())
}

pub(crate) fn remove(connection: &Connection) -> Result<()> {
    connection.execute("DELETE FROM decisions_connection", [])?;
    Ok(())
}
