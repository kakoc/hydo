// seed.mjs: the data model and the accounts of the Directus example, made through Directus's own
// REST API as an administrator makes them in the data studio. It runs once as the one-shot job
// `seed` after Directus is ready, and again in a recovery boot, so every step first looks for
// what it makes.
//
// - The collections `projects` and `tasks`, each with the fields that Directus adds for an
//   accountable collection: who made and changed a row, and when. A task belongs to a project.
//   Both keep their full revision history (accountability "all", the default).
// - The policy and role `Member`: a member opens the data studio and creates, reads, changes and
//   deletes every project and task. Directus 12 keeps a permission rule over rows (such as
//   `user_created = $CURRENT_USER`) for its licensed editions: the free edition answers 403
//   `custom_permission_rules_enabled is a restricted resource`, so a team works on one shared
//   set of rows.
// - Two members, ana@example.com and ben@example.com, the two accounts of hydo's walk.
// - As ana, a first project and two tasks in it, so that the walk's first list is not empty.
//
// Exit 0 when everything is there.
const BASE = process.env.SEED_URL || 'http://127.0.0.1:8055';
const ADMIN = { email: process.env.ADMIN_EMAIL, password: process.env.ADMIN_PASSWORD };
const MEMBERS = ['ana@example.com', 'ben@example.com'];
const PASSWORD = 'hydo-pass-1';

let token = '';

async function api(method, path, body) {
  const r = await fetch(BASE + path, {
    method,
    headers: { 'content-type': 'application/json', ...(token ? { authorization: `Bearer ${token}` } : {}) },
    body: body === undefined ? undefined : JSON.stringify(body),
  });
  const text = await r.text();
  let json = null;
  try {
    json = text ? JSON.parse(text) : null;
  } catch {
    json = null;
  }
  if (!r.ok) throw new Error(`${method} ${path}: ${r.status} ${text.slice(0, 300)}`);
  return json?.data;
}

async function waitReady() {
  for (let i = 0; i < 120; i++) {
    try {
      const r = await fetch(BASE + '/server/ping');
      if (r.ok) return;
    } catch {
      // not up yet
    }
    await new Promise((res) => setTimeout(res, 1000));
  }
  throw new Error('Directus did not answer /server/ping in 120 s');
}

const tracking = [
  {
    field: 'user_created',
    type: 'uuid',
    meta: { special: ['user-created'], interface: 'select-dropdown-m2o', readonly: true, hidden: true, width: 'half' },
    schema: {},
  },
  {
    field: 'date_created',
    type: 'timestamp',
    meta: { special: ['date-created'], interface: 'datetime', readonly: true, hidden: true, width: 'half' },
    schema: {},
  },
  {
    field: 'user_updated',
    type: 'uuid',
    meta: { special: ['user-updated'], interface: 'select-dropdown-m2o', readonly: true, hidden: true, width: 'half' },
    schema: {},
  },
  {
    field: 'date_updated',
    type: 'timestamp',
    meta: { special: ['date-updated'], interface: 'datetime', readonly: true, hidden: true, width: 'half' },
    schema: {},
  },
];

const idField = {
  field: 'id',
  type: 'integer',
  meta: { hidden: true, interface: 'input', readonly: true },
  schema: { is_primary_key: true, has_auto_increment: true },
};

const collections = [
  {
    collection: 'projects',
    meta: { icon: 'folder', display_template: '{{name}}', sort_field: null },
    schema: {},
    fields: [
      idField,
      { field: 'name', type: 'string', meta: { interface: 'input', width: 'full' }, schema: {} },
      { field: 'description', type: 'text', meta: { interface: 'input-multiline', width: 'full' }, schema: {} },
      ...tracking,
    ],
  },
  {
    collection: 'tasks',
    meta: { icon: 'check_box', display_template: '{{title}}' },
    schema: {},
    fields: [
      idField,
      // not required, so that a form that the walk saves with only some fields filled is a write
      { field: 'title', type: 'string', meta: { interface: 'input', width: 'full' }, schema: {} },
      {
        field: 'status',
        type: 'string',
        meta: {
          interface: 'select-dropdown',
          width: 'half',
          options: {
            choices: [
              { text: 'To do', value: 'todo' },
              { text: 'Doing', value: 'doing' },
              { text: 'Done', value: 'done' },
            ],
          },
          display: 'labels',
        },
        schema: { default_value: 'todo' },
      },
      { field: 'due_date', type: 'date', meta: { interface: 'datetime', width: 'half' }, schema: {} },
      { field: 'hours', type: 'integer', meta: { interface: 'input', width: 'half' }, schema: {} },
      { field: 'notes', type: 'text', meta: { interface: 'input-multiline', width: 'full' }, schema: {} },
      { field: 'project', type: 'integer', meta: { interface: 'select-dropdown-m2o', width: 'half', options: { template: '{{name}}' } }, schema: {} },
      ...tracking,
    ],
  },
];

const relations = [
  { collection: 'projects', field: 'user_created', related_collection: 'directus_users' },
  { collection: 'projects', field: 'user_updated', related_collection: 'directus_users' },
  { collection: 'tasks', field: 'user_created', related_collection: 'directus_users' },
  { collection: 'tasks', field: 'user_updated', related_collection: 'directus_users' },
  { collection: 'tasks', field: 'project', related_collection: 'projects', schema: { on_delete: 'SET NULL' } },
];

async function main() {
  await waitReady();
  token = (await api('POST', '/auth/login', ADMIN)).access_token;

  const have = new Set((await api('GET', '/collections')).map((c) => c.collection));
  for (const c of collections) {
    if (!have.has(c.collection)) {
      await api('POST', '/collections', c);
      console.log(`seed: made the collection ${c.collection}`);
    }
  }
  const rels = await api('GET', '/relations');
  for (const r of relations) {
    if (!rels.some((x) => x.collection === r.collection && x.field === r.field)) {
      await api('POST', '/relations', r);
      console.log(`seed: made the relation ${r.collection}.${r.field}`);
    }
  }

  let policy = (await api('GET', '/policies?filter[name][_eq]=Member'))[0];
  if (!policy) {
    policy = await api('POST', '/policies', { name: 'Member', icon: 'badge', app_access: true, admin_access: false, enforce_tfa: false });
    console.log('seed: made the policy Member');
  }
  const perms = await api('GET', `/permissions?filter[policy][_eq]=${policy.id}&limit=-1`);
  for (const collection of ['projects', 'tasks']) {
    for (const action of ['create', 'read', 'update', 'delete']) {
      if (perms.some((p) => p.collection === collection && p.action === action)) continue;
      await api('POST', '/permissions', {
        policy: policy.id,
        collection,
        action,
        fields: ['*'],
        permissions: {},
        validation: {},
      });
      console.log(`seed: ${collection} ${action} for members`);
    }
  }

  let role = (await api('GET', '/roles?filter[name][_eq]=Member'))[0];
  if (!role) {
    role = await api('POST', '/roles', { name: 'Member', icon: 'group' });
    await api('POST', '/access', { role: role.id, policy: policy.id });
    console.log('seed: made the role Member');
  }

  for (const email of MEMBERS) {
    const u = (await api('GET', `/users?filter[email][_eq]=${encodeURIComponent(email)}`))[0];
    if (!u) {
      await api('POST', '/users', { email, password: PASSWORD, role: role.id, first_name: email.split('@')[0], status: 'active' });
      console.log(`seed: made the member ${email}`);
    }
  }
  token = (await api('POST', '/auth/login', { email: MEMBERS[0], password: PASSWORD })).access_token;
  if ((await api('GET', '/items/projects?limit=1')).length === 0) {
    const p = await api('POST', '/items/projects', { name: 'Launch', description: 'The first project' });
    await api('POST', '/items/tasks', { title: 'Write the plan', status: 'doing', hours: 3, project: p.id });
    await api('POST', '/items/tasks', { title: 'Book the room', status: 'todo', due_date: '2026-12-04', project: p.id });
    console.log('seed: made the project Launch and two tasks as ana');
  }
  console.log('seed: done');
}

main().catch((e) => {
  console.error(`seed: ${e.message}`);
  process.exit(1);
});
