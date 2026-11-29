import { defineConfig } from 'vite';
import react from '@vitejs/plugin-react';

// VITE_VARIANT=buggy builds the variant with the planted bugs (src/api.js, src/App.jsx), and
// VITE_VARIANT=users and users-fixed those of Milestone 396 (src/users.jsx);
// build.sh writes them to dist-buggy, dist-users and dist-users-fixed, and the fixed one to
// dist-fixed.
export default defineConfig({ plugins: [react()] });
