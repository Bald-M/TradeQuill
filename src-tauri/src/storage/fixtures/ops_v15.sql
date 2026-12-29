-- 合成的选品任务。历史参数的两个版本使用同一业务编号，试算引用旧版本。
INSERT INTO ops_tasks(id,module,title,input,status,assignee,version,updated_by,updated_at)
VALUES ('019401ab-19ef-7249-8223-000000000011','selection','关键词：文件夹',
        '{"source":"keyword","value":"文件夹"}','screening','Reviewer',3,'human:local','2026-09-01T00:00:00Z');
INSERT INTO ops_task_runs(id,task_id,runner,started_at,ended_at,outcome,quota_used,updated_by,updated_at)
SELECT '019401ab-19ef-7249-8223-000000000012',id,'agent:test',updated_at,'2026-09-01T00:10:00Z',
       'succeeded',1,'agent:test',updated_at FROM ops_tasks;
INSERT INTO ops_evidence(id,task_id,source,tool,arguments,response,response_hash,fetched_at,
                         device,requested_by,quota_used,updated_by,updated_at)
SELECT '019401ab-19ef-7249-8223-000000000013',id,'sellersprite','asin_detail',
       '{"asin":"B0TEST0001","marketplace":"US"}','{}',
       '44136fa355b3678a1146ad16f7e8649e94fb4fc21fe77e8310c060f61caaff8a',
       updated_at,'test','agent:test',1,'agent:test',updated_at FROM ops_tasks;
INSERT INTO ops_usage(id,task_id,evidence_id,source,tool,used_by,quota_used,cached,updated_by,updated_at)
SELECT '019401ab-19ef-7249-8223-000000000014',task_id,id,source,tool,requested_by,1,0,updated_by,updated_at
FROM ops_evidence;
INSERT INTO ops_params(id,version,table_name,param_key,value_kind,value,effective_from,status,
                       entered_by,confirmed_by,confirmed_at,updated_by,updated_at)
SELECT '019401ab-19ef-7249-8223-000000000015',v,'screen_rule','monopoly_max','number',val,
       '2026-01-01','active','human:local','human:local','2026-01-01T00:00:00','human:local','2026-01-01T00:00:00Z'
FROM (SELECT 1 v,'0.55' val UNION ALL SELECT 2,'0.60');
INSERT INTO ops_candidates(id,task_id,marketplace,asin,title,updated_by,updated_at)
SELECT '019401ab-19ef-7249-8223-000000000016',id,'US','B0TEST0001','文件夹样品','agent:test',updated_at
FROM ops_tasks;
INSERT INTO ops_calculations(id,task_id,kind,input,as_of,param_refs,output,breakdown,updated_by,updated_at)
SELECT '019401ab-19ef-7249-8223-000000000017',task_id,'cost.estimate',json_object('candidateId',id),'2026-09-01',
       '[{"id":"019401ab-19ef-7249-8223-000000000015", "version":1,"table":"screen_rule","key":"monopoly_max","effectiveFrom":"2026-01-01","effectiveTo":null}]',
       '{"amount":"10.10"}','[{"item":"试算"}]','agent:test',updated_at FROM ops_candidates;
INSERT INTO ops_metrics(id,candidate_id,name,value,unit,evidence_id,updated_by,updated_at)
SELECT '019401ab-19ef-7249-8223-000000000018',c.id,'price','12.34','USD',e.id,e.updated_by,e.updated_at
FROM ops_candidates c JOIN ops_evidence e ON e.task_id=c.task_id;
INSERT INTO ops_metrics(id,candidate_id,name,value,unit,calculation_id,updated_by,updated_at)
SELECT '019401ab-19ef-7249-8223-000000000019',c.id,'core_keyword_cpc','10.10','USD',a.id,a.updated_by,a.updated_at
FROM ops_candidates c JOIN ops_calculations a ON a.task_id=c.task_id;
INSERT INTO ops_suggestions(id,task_id,kind,params,basis,status,updated_by,updated_at)
SELECT '019401ab-19ef-7249-8223-000000000020',e.task_id,'selection.reportSection',
       a.input,json_object('evidence',json_array(e.id),'calculations',json_array(a.id)),'pending',e.updated_by,e.updated_at
FROM ops_evidence e JOIN ops_calculations a ON a.task_id=e.task_id;
INSERT INTO ops_audit_log(id,action,entity,entity_id,entity_version,detail,updated_by,updated_at)
SELECT '019401ab-19ef-7249-8223-000000000021','create','ops_suggestions',id,1,basis,updated_by,updated_at
FROM ops_suggestions;
