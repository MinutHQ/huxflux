# The packages in an app of their own

`node scripts/check-packed-artifacts.mjs` packs the packages as they would be published, installs them into a copy of this folder outside of the repository, and tries it: types on the server and in the browser, a build with Vite, and two people who edit while the server starts again. Nothing of this repository can be reached there.
