-- Run as pages_runtime on a freshly migrated, multi-user fixture.
DO $seed$
DECLARE
    owner_id uuid := '00000000-0000-0000-0000-000000000001';
    reader uuid := '00000000-0000-0000-0000-000000000002';
    team uuid := '00000000-0000-0000-0000-000000000003';
    session_id uuid := '00000000-0000-0000-0000-000000000004';
    agent uuid := '00000000-0000-0000-0000-000000000005';
    personal uuid := '00000000-0000-0000-0000-000000000006';
    shared uuid := '00000000-0000-0000-0000-000000000007';
    folder uuid := '00000000-0000-0000-0000-000000000008';
    page uuid := '00000000-0000-0000-0000-000000000009';
    other uuid := '00000000-0000-0000-0000-00000000000a';
    pkg uuid := '00000000-0000-0000-0000-00000000000b';
    sub uuid := '00000000-0000-0000-0000-00000000000c';
    link uuid := '00000000-0000-0000-0000-00000000000d';
    manifest bytea := sha256('fixture manifest'::bytea);
    content bytea := '<h1>Common content</h1>'::bytea;
    unique_content bytea := '<title>Atlas</title>'::bytea;
    other_pkg uuid := gen_random_uuid();
    other_sub uuid := gen_random_uuid();
BEGIN
    INSERT INTO principals(id,kind,display_name)
        VALUES (owner_id,'user','Ada'), (reader,'user','Sam'), (team,'group','Astronomy');
    INSERT INTO users(id,administrator,local_login,password_hash)
        VALUES (owner_id,true,'ada','test-only'), (reader,false,'sam','test-only');
    INSERT INTO groups(id,source) VALUES (team,'local');
    INSERT INTO local_members(group_id,user_id) VALUES (team,reader);
    INSERT INTO projects(id,name,owner_id,shared)
        VALUES (personal,'My pages',owner_id,false), (shared,'Team library',owner_id,true);
    INSERT INTO projects(name,owner_id,shared) VALUES ('My pages',reader,false);
    INSERT INTO project_members(project_id,principal_id,role) VALUES (shared,team,'viewer');
    INSERT INTO credentials(id,user_id,kind,label,secret_hash,security_version,csrf_hash,expires_at)
        VALUES (session_id,owner_id,'session','Browser',sha256('browser'::bytea),1,
            sha256('csrf'::bytea),now()+interval '1 hour');
    INSERT INTO credentials(id,user_id,kind,label,secret_hash,security_version,scopes,expires_at)
        VALUES (agent,owner_id,'agent','CLI',sha256('secret'::bytea),1,
            ARRAY['submit','activate'],now()+interval '1 day');
    INSERT INTO credential_projects(credential_id,project_id) VALUES (agent,personal);
    INSERT INTO items(id,project_id,parent_id,kind,title,title_key,created_by,listed)
        VALUES (folder,personal,NULL,'folder','Guides','guides',owner_id,true),
            (page,personal,folder,'page','Atlas','atlas',owner_id,true),
            (other,personal,NULL,'page','Separate','separate',owner_id,true);
    INSERT INTO item_grants(item_id,principal_id,role) VALUES (folder,team,'editor');
    INSERT INTO page_heads(page_id) VALUES (page),(other);
    INSERT INTO blobs(digest,bytes) VALUES (sha256(content),content),(sha256(unique_content),unique_content);
    INSERT INTO packages(id,page_id,manifest_hash) VALUES (pkg,page,manifest),(other_pkg,other,manifest);
    INSERT INTO package_files(package_id,path,media_type,digest)
        VALUES (pkg,'index.html','text/html',sha256(content)),
               (pkg,'extra.html','text/html',sha256(unique_content)),
               (other_pkg,'index.html','text/html',sha256(content));
    UPDATE packages SET sealed = true;
    INSERT INTO submissions(id,page_id,package_id,submitted_by,version_no,state)
        VALUES (sub,page,pkg,agent,1,'activated'),
               (other_sub,other,other_pkg,agent,1,'activated');
    INSERT INTO publications(page_id,version_no,submission_id) VALUES (page,1,sub),(other,1,other_sub);
    INSERT INTO activations(page_id,activation_no,version_no,activated_by)
        VALUES (page,1,1,session_id),(other,1,1,session_id);
    UPDATE page_heads SET active_version=1,activation_no=1;
    INSERT INTO page_text(page_id,version_no,body,folded) VALUES (page,1,'Atlas','atlas');
    INSERT INTO share_links(id,page_id,secret_hash,restricted,snapshot_no,created_by)
        VALUES (link,page,sha256('share'::bytea),true,1,owner_id);
    INSERT INTO link_recipients(link_id,principal_id) VALUES (link,team);
    INSERT INTO view_tickets(secret_hash,page_id,version_no,session_id,expires_at)
        VALUES (sha256('viewer'::bytea),page,1,session_id,now()+interval '5 minutes');
    INSERT INTO recent_items(user_id,item_id,opened_at) VALUES (reader,page,now());
    INSERT INTO receipts(user_id,credential_id,operation_id,project_id,item_id,submission_id,
        request_hash,action,result)
        VALUES (owner_id,agent,gen_random_uuid(),personal,page,sub,
            sha256('request'::bytea),'create_page','{"title":"Atlas"}');
    INSERT INTO audit_events(actor_id,credential_id,event,project_id,item_id)
        VALUES (owner_id,agent,'create_page',personal,page);
END;
$seed$;
