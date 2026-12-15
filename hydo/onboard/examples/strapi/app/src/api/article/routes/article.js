'use strict';

// the core router of the content type, as `strapi generate` writes it
const { factories } = require('@strapi/strapi');

module.exports = factories.createCoreRouter('api::article.article');
