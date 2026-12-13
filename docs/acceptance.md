# Engineering acceptance

Preview builds target Apple Silicon macOS, Linux x64 and experimental Windows x64. Check the workflow run for each specific build. The macOS CI subset covers native WAV and MCP. Run the complete FFmpeg suite locally as well. The public contract comprises the two executables, the v1 JSON job, documented error codes and the output time base. The Rust workspace crates are internal.

| Area | Passing evidence |
|---|---|
| MCP | Check read-only discovery and image previews, path restrictions, compact and full plans, single-use execution and output verification |
| Agent interface | Version, discoverable schema, JSON on success and failure, stdin and file jobs, compatibility with unversioned jobs, bounded inputs |
| Dialogue | Select or drop numbered words or lines, protect required text, remove consecutive duplicates on request, reject ambiguous timing, retime captions through cuts and goals |
| Output integrity | Dry run has no output files. Never overwrite an existing path. Check FFmpeg stream types, duration, codecs and video dimensions before publication. Run read-only `verify` for a full FFmpeg decode, native WAV sample comparison and requested subtitle comparison |
| Audio and video | Offline regression for native WAV, guarded pauses, mastering, time goals, MP4, previews and shots. Confirm decoded samples and stream lengths on fixtures |
| Distribution | Rebuild from tracked sources with the lockfile, run tests and lint, check secrets, include license and dependency notices, package both CLIs with checksums and exercise the extracted package |
| Documentation | Runnable example, migration notes, failure recovery, limitations and reproducible checks |

Packaging requires a clean Git checkout. Only tracked documentation and examples are eligible. ZIP entries use fixed timestamps. Binary hashes can vary with the build environment, so check the supplied digest for each individual archive.

Local acceptance does not authorize a push, release tag, publication, or an independent sign-off. Transcription, translation, editorial decisions and the subjective quality of a cut belong to the caller. Use trusted local inputs. Automatic speech detection is advisory.
