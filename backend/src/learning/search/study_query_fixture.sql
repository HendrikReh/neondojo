-- A synthetic library with imported home presets, overlapping deck
-- memberships, native source annotations and accumulated review history.
CREATE TEMP TABLE fixture(i INTEGER PRIMARY KEY, card BLOB, home INTEGER, deck BLOB, reviewed INTEGER);
WITH RECURSIVE n(i) AS (VALUES(1) UNION ALL SELECT i+1 FROM n WHERE i<48000)
INSERT INTO fixture SELECT i,unhex(printf('%032x',i)),(i-1)/750+1,
    unhex(printf('%032x',(i-1)/750+1)),i%5!=0 FROM n;

INSERT INTO matches(id,filename,format,sha256,white,black,match_length,position_count,created_at,match_no,original,sgf)
SELECT card,'training.sgf','sgf',printf('%064x',i),'White','Black',7,0,0,i,x'','' FROM fixture WHERE i<=128;
INSERT INTO annotations(id,match_uuid,tags,comment,version,updated_at,search_text)
SELECT card,card,'["source"]','A source annotation',1,0,'source annotation' FROM fixture WHERE i<=128;
INSERT INTO decks(id,name,created_at) SELECT DISTINCT deck,printf('Study::Deck %02d',home),0 FROM fixture;
INSERT INTO learning_cards(id,signature,payload,due_at,created_at,updated_at,review_count,tags)
WITH payloads AS (
    SELECT *,iif(i%101=0,'Compare the anchor','Choose the play') AS prompt,
           printf('%032x',i%128+1) AS match_uuid FROM fixture
)
SELECT card,printf('fixture-%d',i),iif(i%7!=0,json_object('kind','anki','prompt',prompt),
    json_object('kind','checker','prompt',prompt,'players',json_array('White','Black'),'played','8/5 6/5',
        'source',json_object('kind','analysis','match_id',match_uuid,'game_no',1,'decision_no',1),
        'position',json_object('id',printf('%032x',i),'match_uuid',match_uuid,'ordinal',0,'game_no',1,
            'ply',1,'player',0,'dice',json_array(3,1),
            'board',json_array(0,-2,0,0,0,0,5,0,3,0,0,0,-5,5,0,0,0,-3,0,-5,0,0,0,0,2,0),
            'position_id','4HPwATDgc/ABMA','gnubg_match_id','cInlAAAAAAAE','notation','8/5 6/5'),
        'solution',json_object('engine','GNUbg','plies',1,'candidates',
            json_array(json_object('rank',1,'notation','8/5 6/5','equity',0.2,'probabilities',json_array()))))),
    1796644800000000 + iif(reviewed=0 OR i%4=0,-1,1)*((i%97)+1)*60000000,0,0,reviewed*6,
    iif(i%23=0,'["race::bearoff"]','[]') FROM payloads;
INSERT INTO deck_cards SELECT deck,card FROM fixture;
INSERT INTO deck_cards SELECT unhex(printf('%032x',home%64+1)),card FROM fixture WHERE i%31=0;
INSERT INTO anki_source_packages VALUES('fixture');
INSERT INTO anki_scheduler_collections VALUES('fixture',1,0,0,4);
INSERT INTO anki_deck_presets(package,source_id,name,settings) VALUES('fixture',1,'Study','{"new":{"perDay":20},"rev":{"perDay":200}}');
INSERT INTO anki_package_decks(package,source_id,name,preset_id)
    SELECT DISTINCT 'fixture',home,printf('Study::Deck %02d',home),1 FROM fixture;
INSERT INTO anki_card_homes(card_id,package,source_id,source_card_id) SELECT card,'fixture',home,i FROM fixture WHERE i%7!=0;
CREATE TEMP TABLE events AS SELECT i,card,home,k, unhex(printf('%032x',i*16+k)) AS request,
    -- Cards divisible by 499 have their first review today.
    iif(i%499=0,1796644800000000-k*1000000,1796644800000000-(7-k)*86400000000-i) AS stamp
    FROM fixture CROSS JOIN (SELECT 1 k UNION ALL SELECT 2 UNION ALL SELECT 3 UNION ALL SELECT 4 UNION ALL SELECT 5 UNION ALL SELECT 6)
    WHERE reviewed;
INSERT INTO review_sessions(id,card_id,card_version,expires_at) SELECT request,card,k,stamp FROM events;
INSERT INTO card_reviews SELECT card,request,request,'good',json_object('review_count',k),stamp FROM events;
INSERT INTO anki_deck_answers SELECT card,request,printf('Study::Deck %02d',home),
    date(stamp/1000000,'unixepoch','localtime','-4 hours'),iif(k=1,0,2) FROM events WHERE i%7!=0;
DROP TABLE events;
DROP TABLE fixture;
ANALYZE;
