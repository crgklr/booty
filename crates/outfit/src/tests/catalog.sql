INSERT INTO systems VALUES(1,'naomi','NAOMI',1,NULL,'#F26B3A','#141014','#141014','#FFFFFF'),(3,'triforce','Triforce',3,NULL,'#1C66B8','#FFFFFF','#F2C230','#141014');
INSERT INTO system_crops SELECT id,'foot',0,0,0.5,1 FROM systems UNION ALL SELECT id,'square',0,0,1,1 FROM systems;
INSERT INTO games(id,title,sort_title,system_id,main_title,rest_of_title,field,text,accent,accent_text) VALUES
  (1,'Alpha','alpha',1,'Alpha','','#010203','#FFFFFF','#FFFFFF','#000000'),
  (2,'Beta: The Second','beta',1,'Beta','The Second','#010203','#FFFFFF','#FFFFFF','#000000'),
  (3,'Gamma','gamma',3,'Gamma','','#010203','#FFFFFF','#FFFFFF','#000000');
INSERT INTO inside_titles VALUES('alpha',1,'file',0,'confirmed',NULL),('beta',2,'file',0,'confirmed',NULL);
INSERT INTO known_files VALUES('gamma.bin',3,NULL);
INSERT INTO game_sources VALUES(1,'screenscraper','56','11',NULL),(2,'screenscraper','227','22',NULL);
