# Self-contained wallabag image for hydo (the Compose file's image expects a bind-mounted
# source tree and a network at run time). Same PHP version and extensions as docker/php.
FROM php:8.1-cli-bookworm
RUN apt-get update && apt-get install -y --no-install-recommends \
      git unzip curl libicu-dev libxml2-dev libpng-dev libjpeg-dev libwebp-dev \
      libfreetype6-dev libsqlite3-dev libtidy-dev libonig-dev libzip-dev zlib1g-dev sqlite3 \
 && docker-php-ext-configure gd --with-freetype --with-jpeg --with-webp \
 && docker-php-ext-install -j4 bcmath gd gettext intl opcache pdo pdo_sqlite sockets tidy zip
COPY --from=composer:2 /usr/bin/composer /usr/local/bin/composer
WORKDIR /var/www/html
COPY . /var/www/html
# Compose's env.example values, with PHP's file sessions for the CLI server.
# parameters.yml from the Compose template: each ${VAR:-default} takes its default, with
# Compose's env.example values for the ones below. (GNU envsubst has no ":-" defaults.)
RUN sed -E -e 's|\$\{DOMAIN_NAME:-[^}]*\}|http://localhost:8000|' -e 's|\$\{SECRET:-~\}|ch4n63m31fy0uc4n|' \
      -e "s|'\\$\{DATABASE_PATH:-(\"[^\"]*\")\}'|'\\1'|" -e 's|\$\{[A-Z_]+:-([^}]*)\}|\1|g' \
      docker/php/config/parameters.yml > app/config/parameters.yml \
 && sed -i "s|^\(    database_path:\).*|\1 '%kernel.project_dir%/data/db/wallabag.sqlite'|" app/config/parameters.yml && cat app/config/parameters.yml \
 && COMPOSER_ALLOW_SUPERUSER=1 composer install --no-dev --no-scripts --no-interaction --prefer-dist -o \
 && mkdir -p data/db web/assets && rm -rf var/cache/* && php bin/console cache:warmup --env=prod \
 && mkdir -p data/db web/assets && rm -rf /root/.composer .git
# SQLITE_SYNC=EXTRA (docker build --build-arg SQLITE_SYNC=EXTRA): run PRAGMA synchronous = <value>
# on every SQLite connection that Doctrine opens, as a fix in wallabag would. Empty: SQLite's default.
ARG SQLITE_SYNC=
RUN if [ -n "$SQLITE_SYNC" ]; then f=vendor/doctrine/dbal/src/Driver/PDO/SQLite/Driver.php \
 && grep -q 'return new Connection($pdo);' $f \
 && sed -i "s|        return new Connection(\$pdo);|        \$pdo->exec('PRAGMA synchronous = $SQLITE_SYNC');\n        return new Connection(\$pdo);|" $f \
 && grep -n 'PRAGMA synchronous' $f; fi
# Production's PHP settings: no notices in the output (with them, PHP 8.1's deprecation notices
# from Guzzle 5 break the session of wallabag:install and the JSON of the API).
RUN printf 'display_errors=Off\nlog_errors=On\nerror_reporting=E_ALL & ~E_DEPRECATED\nmemory_limit=512M\ndate.timezone=Europe/Paris\n' \
      > /usr/local/etc/php/conf.d/zz-wallabag.ini
# Install at build time (schema, admin wallabag/wallabag) and create one API client, so that
# the data volume starts from an initialized database (copy_up).
RUN php bin/console wallabag:install --env=prod --no-interaction \
 && sqlite3 data/db/wallabag.sqlite "insert into wallabag_oauth2_clients (random_id, redirect_uris, secret, allowed_grant_types, user_id, name) values ('hydoclientid', 'a:0:{}', 'hydoclientsecret', 'a:2:{i:0;s:8:\"password\";i:1;s:13:\"refresh_token\";}', 1, 'hydo'); select id from wallabag_oauth2_clients; pragma journal_mode" \
 && test "$(sqlite3 data/db/wallabag.sqlite 'select count(*) from wallabag_user')" = 1 \
 && rm -rf var/cache/* && php bin/console cache:warmup --env=prod && chmod -R a+rwX var data
