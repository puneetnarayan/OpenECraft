- **History of a project folder:** the changes of the editor and of the command line
  are kept in `history/` of the project folder, which is committed to git: one file per
  computer, editing session and day (the runs of the command line one per day and git
  branch), so two branches merge their history without a conflict. Each file starts with
  the hashes of the files it follows, so a missing or changed file is found.
