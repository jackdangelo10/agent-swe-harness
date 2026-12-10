# Resolve Claude hook executables

Fresh installs and reinitialization must work in a minimal hook shell, preserve explicit executable paths, and keep unrelated settings. Open ambiguities: none. Extend the generated command's search path with Cargo's bin directory. This keeps shared settings portable and preserves existing PATH-based installs. Embedding the installer's absolute path would bind settings to one account. Reuse the settings merger and its existing reconciliation statistics. No new concepts or dependencies.
