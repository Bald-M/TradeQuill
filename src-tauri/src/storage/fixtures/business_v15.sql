-- Synthetic records for the schema 15 layout, after the customer workflow in schema_v2.sql.
-- Deliberately use different numbers for row ids, quote series and linked records.
INSERT INTO products(id,sku,name,unit,parameters_json,lead_time_note)
VALUES(71,'SYN-71','Widget','pcs','[]','');
INSERT INTO suppliers(id,name_key,data)
VALUES(72,'factory','{"name":"Factory","contact":"","email":"","phone":"","address":"","notes":"","archived":false}');
INSERT INTO supplier_offers(id,product_id,supplier_id,data)
VALUES(73,71,72,'{"productId":71,"supplierId":72,"supplierCode":"A","currency":"USD","notes":"","active":true}');
INSERT INTO commerce_settings(key,value) VALUES('seller','Example Seller');
INSERT INTO quote_series(id) VALUES(81);
INSERT INTO quote_records(id,customer_id,inquiry_id,quoted_on,content,amount_minor,currency)
VALUES(82,11,21,'2026-09-08','QT-000081-R1',1575,'USD');
INSERT INTO quote_versions(quote_id,series_id,revision,request_key,data)
VALUES(82,81,1,'legacy-quote-82','{
  "quoteId":82,"seriesId":81,"revision":1,"number":"QT-000081-R1",
  "customer":{"name":"Legacy Buyer","company":"Example Ltd","email":"","phone":"","country":"US"},
  "customerId":11,"inquiryId":21,"quotedOn":"2026-09-08","validUntil":"2026-10-08",
  "seller":"Example Seller","terms":"FOB","currency":"USD","discount":"0.00","tax":"0.00","freight":"0.00",
  "lines":[{"productId":71,"product":{"code":"SYN-71","name":"Widget","parameters":[],"unit":"pcs",
           "notes":"","archived":false},"quantity":"3.000","unitPrice":"5.2500"}],
  "lineAmounts":["15.75"],"belowMoq":[],"subtotal":"15.75","total":"15.75"
}');
INSERT INTO orders(id,source_quote_id,series_id,customer_id,ordered_on,status,version,data)
SELECT 83,82,81,11,'2026-09-09','draft',1,
       json_object('number','SO-000083','sourceQuoteId',82,'quote',json(data),'orderedOn','2026-09-09',
                   'status','draft','notes','','version',1,'costs',json('[]'),'costsComplete',json('false'),
                   'completenessNote','','profit',json('{"missingRates":0,"complete":false}'))
FROM quote_versions WHERE quote_id=82;
INSERT INTO order_quote_sources(quote_id,order_id) VALUES(82,83);
INSERT INTO order_history(id,order_id,action,data) SELECT 84,id,'Draft',data FROM orders WHERE id=83;

INSERT INTO knowledge_documents(id,title,product_id,tags_json,source,kind,status,visibility,current_version)
VALUES(91,'Legacy manual',71,'[]','fixture','file','confirmed','internal',2);
INSERT INTO knowledge_contents(id,fingerprint,file_bytes) VALUES(93,'sparse',X'6100FF62');
INSERT INTO knowledge_versions(document_id,version,format,file_name,digest,content_id)
VALUES(91,1,'txt','old.txt','digest',93),(91,2,'txt','new.txt','digest',93);
INSERT INTO knowledge_content_pages(content_id,page,text) VALUES(93,1,'Legacy text'),(93,2,'Second page');
INSERT INTO knowledge_import_previews(token,file_name,format,digest,file_bytes,pages_json)
VALUES('synthetic-preview','pending.txt','txt','other',X'0012','[]');

INSERT INTO lead_candidates(id,domain,name,status,evidence) VALUES(101,'buyer.example','Buyer','saved','[]');
INSERT INTO lead_evaluations(candidate_id,profile,evidence_hash,rule_version,result)
VALUES(101,'{"product":"Widget","country":"US","buyerType":"any","exclusions":[]}','old','lead-rules-v2',
       '{"ruleVersion":"lead-rules-v2","findings":[],"matchScore":0,"evidenceScore":0,
         "grade":"needs-verification","conflicts":[],"nextSteps":[]}');
INSERT INTO lead_reviews(candidate_id,priority,reason,note) VALUES(101,'normal','','Review');
INSERT INTO lead_customer_links(candidate_id,customer_id,mode) VALUES(101,11,'linked');
INSERT INTO lead_briefs(candidate_id,body,generation,evaluated_at,adopted_digest)
SELECT candidate_id,'Brief','{"provider":"openai","model":"mock","endpoint":"https://example.com",
                               "generatedAt":"2026-09-01T00:00:00Z"}',evaluated_at,'fixture'
FROM lead_evaluations WHERE candidate_id=101;

INSERT INTO chat_sessions(id,title,provider,model,created_at,updated_at)
VALUES(111,'Session','openai','mock','2026-09-01T00:00:00Z','2026-09-01T00:00:00Z');
INSERT INTO chat_messages(id,session_id,role,content,status,created_at)
VALUES(112,111,'user','Message','complete','2026-09-01T00:00:00Z');
