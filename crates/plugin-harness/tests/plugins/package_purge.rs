use plugin_harness::scenario;

scenario!(deletes_nothing_without_a_package, |app| {
   drop(app.command("package-purge", "count"));
   drop(app.command("package-purge", "start"));

   assert_eq!(app.requests(), []);
});
