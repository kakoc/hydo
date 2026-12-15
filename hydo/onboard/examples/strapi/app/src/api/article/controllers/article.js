'use strict';

// the core controller of the content type, as `strapi generate` writes it
const { factories } = require('@strapi/strapi');

module.exports = factories.createCoreController('api::article.article');
