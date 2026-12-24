//! Local owner-only aggregate for the actual MCP and Code Mode dispatch paths.
//! No arguments, client identities, results, commands or telemetry are retained.
use super::*;

#[derive(Debug,Clone,PartialEq,Eq)]
pub(crate) struct McpToolUsage {
    pub calls:i64,
    pub nested_calls:i64,
    pub completed:i64,
    pub errors:i64,
    pub last_used_at:i64,
}

impl Store {
    pub(crate) fn record_mcp_tool_started(&self,name:&'static str)->Result<()> {
        self.record_mcp_tool_invocation(name,false)
    }
    pub(crate) fn record_mcp_tool_invocation(&self,name:&'static str,nested:bool)->Result<()> {
        self.0.lock().unwrap().execute("INSERT INTO local_mcp_tool_usage
            (name,calls,nested_calls,completed,errors,last_used_at) VALUES(?1,1,?2,0,0,unixepoch())
            ON CONFLICT(name) DO UPDATE SET calls=calls+1,nested_calls=nested_calls+excluded.nested_calls,
            last_used_at=max(last_used_at,excluded.last_used_at)",params![name,nested]).map_err(err)?;
        Ok(())
    }
    pub(crate) fn record_mcp_tool_finished(&self,name:&'static str,failed:bool)->Result<()> {
        self.0.lock().unwrap().execute("UPDATE local_mcp_tool_usage SET completed=completed+?2,errors=errors+?3
            WHERE name=?1 AND completed+errors<calls",params![name,!failed,failed]).map_err(err)?;
        Ok(())
    }
    pub(crate) fn local_mcp_tool_usage(&self)->Result<std::collections::BTreeMap<String,McpToolUsage>> {
        self.require_pool_owner()?;
        let db=self.0.lock().unwrap();
        let mut stmt=db.prepare("SELECT name,calls,nested_calls,completed,errors,last_used_at FROM local_mcp_tool_usage").map_err(err)?;
        let rows=stmt.query_map([],|r|Ok((r.get(0)?,McpToolUsage{calls:r.get(1)?,nested_calls:r.get(2)?,completed:r.get(3)?,errors:r.get(4)?,last_used_at:r.get(5)?}))).map_err(err)?;
        rows.collect::<rusqlite::Result<_>>().map_err(err)
    }
}
