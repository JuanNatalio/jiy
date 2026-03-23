# Jiy — Build Your Own Git

A simplified Git built from scratch in Rust to learn Git internals.

## Tech

- **Language:** Rust
- **Crates:** `sha1`, `flate2`, `hex`
- **Repo dir:** `.jiy` (instead of `.git`)

---

## The Mental Model

Git is a **content-addressable filesystem** with a thin version-control layer on top. Every piece of data is stored by the SHA-1 hash of its content.

3 object types in `.jiy/objects/`:

| Type   | What it stores                                                     |
|--------|--------------------------------------------------------------------|
| blob   | Raw contents of a single file                                      |
| tree   | Directory listing: maps filenames → blob/tree hashes               |
| commit | Snapshot: points to a tree, a parent commit, has author/message    |

Object storage format:
1. Build header: `"{type} {size}\0{content}"`
2. SHA-1 hash the whole thing → that's the object's address
3. zlib-compress it
4. Write to `.jiy/objects/{hash[0..2]}/{hash[2..]}`

---

## Implementation Steps

### Step 1: `init` — DONE
Create `.jiy/` skeleton: `objects/`, `refs/heads/`, `HEAD` file.

### Step 2: `write_object` / `read_object` — DONE
Core primitives. `write_object(type, content)` hashes, compresses, and stores. `read_object(hash)` decompresses and parses.

### Step 3: `add` — DONE
Read file → `write_object("blob", content)` → update `.jiy/index` (plaintext: `{hash} {filename}` per line).

### Step 4: `commit` — DONE
Read index → build tree object → find parent from HEAD → build commit object → update `refs/heads/master`.

### Step 5: `log` — DONE
Read HEAD → follow commit chain via `parent` field → print each commit.

### Step 6: `status` — DONE
Compare three states:
- **Working directory** — actual files on disk
- **Index** — what's staged (`.jiy/index`)
- **HEAD commit** — last committed tree

Report:
- Files in working dir but not in index → **untracked**
- Files in index that differ from HEAD tree → **staged changes**
- Files in working dir that differ from index → **unstaged changes**

"Differ" = hash file content, compare to stored hash.

### Step 7: `push` (local-only) — DONE
Copy missing objects to a destination bare repo + update its `refs/heads/master`.

1. Open a second bare repo at `dest_path`
2. Walk from current commit backward through parents
3. For each commit (and its tree/blobs), check if object exists in destination
4. Copy missing objects
5. Update destination's `refs/heads/master`

### Step 8: Refactor — Extract helpers — TODO
DRY up repeated logic before adding more features.

1. **`hash_object(type, content)`** — like `write_object` but only returns the hash, doesn't write to disk. Use in `status` so it stops creating blobs as a side effect.
2. **`parse_commit(hash)`** — returns a struct `{ tree, parent, message }`. Replace manual `starts_with("tree ")`/`starts_with("parent ")` parsing in `log`, `status`, `push`.
3. **`get_head_commit()`** — reads HEAD → resolves ref → returns `Option<String>` (None if no commits yet). Replace the repeated HEAD-reading logic in `commit`, `log`, `status`, `push`.

### Step 9: `status` before first commit — TODO
Handle the case where `refs/heads/master` doesn't exist yet (fresh repo, no commits). Treat the HEAD tree as empty — everything in the index is "staged (new file)", everything on disk is untracked.

### Step 10: Recursive file support — TODO
`status` only reads files in `.` via `read_dir(".")`. It skips directories, so files like `src/main.rs` never appear.

1. Write a `walk_dir(path)` helper that recursively collects all file paths (skipping `.jiy/` and `target/`)
2. Use it in `status` instead of `fs::read_dir(".")`

### Step 11: `.jiyignore` — TODO
Skip files/directories that shouldn't be tracked.

1. Read `.jiyignore` from the repo root (one pattern per line, e.g. `target/`, `.git/`, `*.o`)
2. Apply patterns when walking the working directory in `status` and when listing untracked files
3. Simple glob matching is fine — exact prefix match for directories, suffix match for extensions

### Step 12: `rm` — TODO
Remove a file from the index (unstage it).

1. Read `.jiy/index`, filter out the line matching the given filename
2. Write the updated index back
3. Does NOT delete the file from disk (like `git rm --cached`)

### Step 13: `diff` — TODO
Show line-by-line content differences.

1. **`diff` (no args)** — compare working dir vs index (unstaged changes)
2. **`diff --staged`** — compare index vs HEAD tree (staged changes)
3. For each changed file: read both versions, do a simple line-by-line comparison, print added/removed lines with `+`/`-` prefixes

### Step 14: `branch` / `checkout` — TODO
Support multiple branches.

1. **`branch <name>`** — create `refs/heads/<name>` pointing to the current commit
2. **`branch`** (no args) — list all branches, mark current one with `*`
3. **`checkout <name>`** — update HEAD to `ref: refs/heads/<name>`
4. Update `commit` to read HEAD dynamically instead of hardcoding `master`

### Step 15: `clone` (local-only) — TODO
The reverse of `push` — copy a repo.

1. Create a new directory with `init`
2. Copy all objects from source `.jiy/objects/` to destination
3. Copy `refs/heads/master` so the clone knows what commit it's on
4. Read the HEAD tree and write files to the working directory (checkout)

---

## Rust Quick Reference

### SHA-1 hashing
```rust
use sha1::{Sha1, Digest};
let hash = Sha1::digest(b"blob 5\0hello");
let hex = hex::encode(&hash);
```

### zlib compress
```rust
use flate2::write::ZlibEncoder;
let mut encoder = ZlibEncoder::new(Vec::new(), Compression::default());
encoder.write_all(&data)?;
let compressed = encoder.finish()?;
```

### zlib decompress
```rust
use flate2::read::ZlibDecoder;
let mut decoder = ZlibDecoder::new(&data[..]);
let mut decompressed = Vec::new();
decoder.read_to_end(&mut decompressed)?;
```

### Paths
```rust
use std::path::PathBuf;
let mut path = PathBuf::from(".jiy/objects");
path.push(&hash[..2]);
path.push(&hash[2..]);
```

---

## Testing

After each step, verify manually:
1. `cargo run -- init` → `.jiy/` structure created
2. `cargo run -- add test.txt` → new object in `.jiy/objects/`, index updated
3. `cargo run -- commit -m "msg"` → `refs/heads/master` has a hash, 2 new objects (tree + commit)
4. `cargo run -- log` → prints commit history
5. Modify file without staging → `cargo run -- status` → shows unstaged changes
6. `cargo run -- push remote_repo/.jiy` → objects copied, remote master updated
7. After refactor: run all above tests again to confirm nothing broke
8. `cargo run -- init` then `cargo run -- status` → should not crash (no commits yet)
9. `cargo run -- add src/main.rs` then `cargo run -- status` → `src/main.rs` shows correctly
10. Add `.jiyignore` with `target/` → `cargo run -- status` → target files hidden
11. `cargo run -- add test.txt` then `cargo run -- rm test.txt` → file removed from index
12. Modify a file → `cargo run -- diff` → shows line changes
13. `cargo run -- branch dev` → `cargo run -- branch` → lists `master` and `dev`
14. `cargo run -- clone .jiy ../clone-test` → clone has all objects and working files
