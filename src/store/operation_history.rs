//! Bounded metadata-only view of the exact Worker's recorded operations.
//! No canonical command/argument/output is returned or re-executed.
use super::*;
use serde_json::{Value,json};
use crate::pool;

impl Store {
    pub(crate) fn managed_list_operations(&self,run:&str,token:&str,assignment:&str,args:&Value)->Result<Value>{
        let text=|key:&str,max:usize|->Result<Option<&str>>{args.get(key).map(|v|v.as_str().filter(|v|!v.is_empty()&&v.len()<=max).ok_or_else(||format!("Invalid {key}"))).transpose()};
        let integer=|key:&str,min:i64,max:i64|->Result<Option<i64>>{args.get(key).map(|v|v.as_i64().filter(|v|*v>=min&&*v<=max).ok_or_else(||format!("Invalid {key}"))).transpose()};
        let tool=text("tool_name",100)?;let status=text("status",32)?;let filter_assignment=text("assignment_filter",64)?;let project=text("project_root",32767)?;
        let since=integer("since_unix",0,i64::MAX)?;let until=integer("until_unix",0,i64::MAX)?;
        if since.zip(until).is_some_and(|(a,b)|a>b){return Err("since_unix must not exceed until_unix".into());}
        if status.is_some_and(|s|!matches!(s,"queued"|"pending"|"running"|"succeeded"|"failed"|"cancelled"|"expired"|"denied"|"unknown"|"interrupted")){return Err("Invalid operation status filter".into());}
        if filter_assignment.is_some_and(|s|Uuid::parse_str(s).is_err()){return Err("Invalid assignment_filter".into());}
        let before=integer("before_id",1,i64::MAX)?;let limit=integer("limit",1,100)?.unwrap_or(50);
        let db=self.0.lock().unwrap();let runtime=pool_store::check_runtime(&db,run,token)?;
        if runtime.role!=pool::WORKER{return Err("Operation history is available only to a Worker with its current assigned conversation".into());}
        let a=pool_store::check_assignment(&db,&runtime,assignment)?;
        let identity:String=db.query_row("SELECT agent_ref FROM pool_agent_runs WHERE run_id=?1",[run],|r|r.get(0)).optional().map_err(err)?.ok_or("Worker identity unavailable")?;
        // Metadata comes from the existing compact history projection, not
        // messages.text or raw byte capture. Source and current-chat join are
        // independently checked, including the origin of historical rows.
        const BASE:&str="WITH owned AS MATERIALIZED (
            SELECT o.message_id AS id,o.assignment_id AS assignment,pc.status,t.sent_at AS created_at,
                CASE json_extract(v.preview,'$.operation.kind')
                    WHEN 'code_mode' THEN 'managed_exec'
                    WHEN 'coding' THEN CASE json_extract(v.preview,'$.operation.tool.name')
                        WHEN 'mcp' THEN 'managed_'||json_extract(v.preview,'$.operation.tool.request.kind')
                        WHEN 'search' THEN 'managed_search_files'
                        WHEN 'read_files' THEN 'managed_read_file'
                        WHEN 'rust_navigation' THEN 'managed_lsp'
                        ELSE 'managed_'||json_extract(v.preview,'$.operation.tool.name') END
                    WHEN 'read_files' THEN 'managed_read_file'
                    WHEN 'read_file' THEN 'managed_read_file'
                    WHEN 'apply_patch' THEN 'managed_apply_patch'
                    ELSE coalesce(json_extract(v.preview,'$.operation.kind'),'unknown') END AS tool,
                json_extract(v.preview,'$.elapsed_ms') AS duration_ms,
                json_extract(v.preview,'$.exit_code') AS exit_code,
                json_extract(v.preview,'$.root') AS project
            FROM pool_agent_runs ar JOIN pool_message_origin o ON o.run_id=ar.run_id
            JOIN pool_assignments a ON a.id=o.assignment_id AND a.run_id=o.run_id AND a.chat_id=?1
            JOIN proxy_calls pc ON pc.message_id=o.message_id
            JOIN messages m ON m.id=o.message_id AND m.agent=?1 AND m.role='tool'
            LEFT JOIN history_tool_previews v ON v.message_id=o.message_id
            LEFT JOIN message_times t ON t.message_id=o.message_id
            WHERE ar.agent_ref=?2 AND o.source='managed_proxy' AND o.role='worker'
        ), filtered AS MATERIALIZED (SELECT * FROM owned WHERE (?3 IS NULL OR tool=?3) AND (?4 IS NULL OR status=?4)
                AND (?5 IS NULL OR created_at>=?5) AND (?6 IS NULL OR created_at<=?6)
                AND (?7 IS NULL OR assignment=?7) AND (?8 IS NULL OR project=?8)) ";
        let mut q=db.prepare(&format!("{BASE} SELECT id,assignment,status,created_at,tool,duration_ms,exit_code FROM filtered WHERE (?9 IS NULL OR id<?9) ORDER BY id DESC LIMIT ?10")).map_err(err)?;
        let mut rows=q.query_map(params![a.chat_id,identity,tool,status,since,until,filter_assignment,project,before,limit+1],|r|Ok(json!({"operation_id":r.get::<_,i64>(0)?,"assignment_id":r.get::<_,String>(1)?,"status":r.get::<_,String>(2)?,"created_at_unix":r.get::<_,Option<i64>>(3)?,"tool_name":r.get::<_,Option<String>>(4)?,"elapsed_ms":r.get::<_,Option<i64>>(5)?,"exit_code":r.get::<_,Option<i64>>(6)?}))).map_err(err)?.collect::<rusqlite::Result<Vec<_>>>().map_err(err)?;
        let has_more=rows.len()>limit as usize;rows.truncate(limit as usize);let next=has_more.then(||rows.last().and_then(|v|v["operation_id"].as_i64())).flatten();
        let mut q=db.prepare(&format!("{BASE} SELECT status,count(*),max(id),sum(coalesce(duration_ms,0)),count(duration_ms) FROM filtered GROUP BY status")).map_err(err)?;
        let groups=q.query_map(params![a.chat_id,identity,tool,status,since,until,filter_assignment,project],|r|Ok((r.get::<_,String>(0)?,r.get::<_,i64>(1)?,r.get::<_,i64>(2)?,r.get::<_,i64>(3)?,r.get::<_,i64>(4)?))).map_err(err)?.collect::<rusqlite::Result<Vec<_>>>().map_err(err)?;
        let mut counts=serde_json::Map::new();let(mut total,mut duration,mut measured,mut latest)=(0i64,0i64,0i64,None::<i64>);
        for (status,n,last,ms,k) in groups{counts.insert(status,json!(n));total=total.saturating_add(n);duration=duration.saturating_add(ms);measured=measured.saturating_add(k);latest=Some(latest.map_or(last,|x|x.max(last)));}
        Ok(json!({"scope":"own_identity_current_chat","current_assignment_id":a.id,"operations":rows,"has_more":has_more,"next_before_id":next,"aggregate":{"count":total,"counts_by_status":counts,"last_operation_id":latest,"sum_elapsed_ms":duration,"measured_elapsed_count":measured},"metadata_only":true,"aggregate_scope":"all matching authorized receipts, independent of page cursor; live snapshot; elapsed sum may overlap parallel/nested work and is not wall-clock duration","history_access":"Previous assignments are metadata only; managed_get_operation retains its exact current-assignment and working-directory checks"}))
    }
}
