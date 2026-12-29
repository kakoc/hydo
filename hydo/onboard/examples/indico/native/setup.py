# setup.py <limit> [forms]: an admin, a meeting, and <forms> registration forms (default 1) open
# now, each with a registration limit; prints {"event": id, "regform": first id, "regforms": [ids]}.
# Run with Indico's Python in the web container.
import json, sys
from datetime import timedelta
from indico.web.flask.app import make_app
app = make_app()
with app.test_request_context():
    from indico.core.db import db
    from indico.modules.users import User
    from indico.modules.categories import Category
    from indico.modules.events.models.events import EventType
    from indico.modules.events import Event
    from indico.modules.events.registration.models.forms import RegistrationForm
    from indico.modules.events.registration.util import create_personal_data_fields
    from indico.util.date_time import now_utc
    user = User.query.filter_by(is_admin=True).first()
    if user is None:
        user = User(first_name='Admin', last_name='Hydo', email='admin@hydo.dev', is_admin=True)
        db.session.add(user)
        db.session.flush()
    now = now_utc()
    event = Event(category=Category.get_root(), title='Limited meeting', creator=user,
                  start_dt=now + timedelta(days=7), end_dt=now + timedelta(days=7, hours=2),
                  timezone='UTC', type_=EventType.meeting)
    db.session.add(event)
    db.session.flush()
    from indico.modules.events.features.util import set_feature_enabled
    set_feature_enabled(event, 'registration', True)
    ids = []
    for k in range(int(sys.argv[2]) if len(sys.argv) > 2 else 1):
        regform = RegistrationForm(event=event, title=f'Registration {k + 1}', currency='EUR',
                                   registration_limit=int(sys.argv[1]), require_captcha=False,
                                   start_dt=now - timedelta(days=1),
                                   end_dt=now + timedelta(days=6))
        create_personal_data_fields(regform)
        db.session.add(regform)
        db.session.flush()
        ids.append(regform.id)
    db.session.commit()
    print(json.dumps({'event': event.id, 'regform': ids[0], 'regforms': ids,
                      'fields': [f.html_field_name for f in regform.active_fields]}))
