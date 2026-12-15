'use strict';

// the core service of the content type, as `strapi generate` writes it
const { factories } = require('@strapi/strapi');

module.exports = factories.createCoreService('api::article.article');
