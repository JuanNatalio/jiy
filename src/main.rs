use flate2::Compression;
use flate2::read::ZlibDecoder;
use flate2::write::ZlibEncoder;
use sha1::{Digest, Sha1};
use std::env::args;
use std::fs::{self, DirEntry};
use std::io::{Error, Read, Write};
use std::path::Path;
use glob_match::glob_match;

const JIY_DIR: &str = ".jiy";

struct Commit {
    tree: String,
    parent: Option<String>,
    message: String,
}

fn parse_commit(hash: &str) -> Result<Commit, Error> {
    let (header, content) = read_object(hash)?;
    if !header.starts_with("commit ") {
        return Err(Error::new(
            std::io::ErrorKind::InvalidData,
            "Not a commit object",
        ));
    }
    let content_str = String::from_utf8_lossy(&content);
    let mut tree = None;
    let mut parent = None;
    let mut message = String::new();
    for line in content_str.lines() {
        if line.starts_with("tree ") {
            tree = Some(line[5..].to_string());
        } else if line.starts_with("parent ") {
            parent = Some(line[7..].to_string());
        } else if line.is_empty() {
            message = content_str
                .splitn(2, "\n\n")
                .nth(1)
                .unwrap_or("")
                .to_string();
            break;
        }
    }
    Ok(Commit {
        tree: tree
            .ok_or_else(|| Error::new(std::io::ErrorKind::InvalidData, "Missing tree in commit"))?,
        parent,
        message,
    })
}

fn hash_object(obj_type: &str, content: &[u8]) -> String {
    let header = format!("{} {}\0", obj_type, content.len());
    let data = [header.as_bytes(), content].concat();
    let hex_hash = hex::encode(Sha1::digest(&data));
    hex_hash
}

fn get_head_commit() -> Result<Option<String>, Error> {
    let head_path = format!("{}/HEAD", JIY_DIR);
    let head_content = fs::read_to_string(&head_path)?;
    let trimmed = head_content.trim();
    if trimmed.starts_with("ref: ") {
        let ref_path = format!("{}/{}", JIY_DIR, &trimmed[5..]);
        match fs::read_to_string(&ref_path) {
            Ok(hash) => Ok(Some(hash.trim().to_string())),
            Err(_) => Ok(None),
        }
    } else {
        Ok(Some(trimmed.to_string()))
    }
}

fn normalize_path(path: &Path) -> String {
    path.to_string_lossy().replace('\\', "/")
}

fn walk_dir(path: &str, ignore_patterns: &[String]) -> Result<Vec<DirEntry>, Error> {
    let mut dir_entries = Vec::new();
    for entry in fs::read_dir(path)? {
        let entry = entry?;
        let name = entry.file_name();
        if name == ".jiy" {
            continue;
        }

        let entry_type = entry.file_type()?;
        let full_path = normalize_path(&entry.path());
        let rel_path = full_path.trim_start_matches("./");

        if should_ignore(rel_path, entry_type.is_dir(), ignore_patterns) {
            continue;
        }

        if entry_type.is_dir() {
            dir_entries.extend(walk_dir(&entry.path().to_string_lossy(), ignore_patterns)?);
        } else {
            dir_entries.push(entry);
        }
    }
    Ok(dir_entries)
}

fn load_ignore_patterns() -> Vec<String> {
    let ignore_path = format!(".jiyignore");
    let mut ignore_patterns = Vec::new();
    for pattern in fs::read_to_string(&ignore_path).unwrap_or_default().lines() {
        if pattern.trim().is_empty() || pattern.trim().starts_with('#') {
            continue;
        }
        ignore_patterns.push(pattern.trim().to_string());
    }
    ignore_patterns
}

fn should_ignore(path: &str, is_dir: bool, ignore_patterns: &[String]) -> bool {
    for pattern in ignore_patterns {
        let trimmed = pattern.trim();
        if trimmed.ends_with('/') {
            if !is_dir {
                continue;
            }
            let dir_prefix = trimmed.trim_end_matches('/');
            if path == dir_prefix || path.starts_with(&format!("{}/", dir_prefix)) {
                return true;
            }
            continue;
        }

        if glob_match(trimmed, path) {
            return true;
        }
    }
    false
}

fn cmd_init() -> Result<(), Error> {
    fs::create_dir_all(format!("{}/objects", JIY_DIR))?;
    fs::create_dir_all(format!("{}/refs/heads", JIY_DIR))?;
    fs::write(format!("{}/HEAD", JIY_DIR), "ref: refs/heads/master\n")?;
    println!("Initialized empty Jiy repository in .jiy");
    Ok(())
}

fn write_object(obj_type: &str, content: &[u8]) -> Result<String, Error> {
    let header = format!("{} {}\0", obj_type, content.len());
    let data = [header.as_bytes(), content].concat();
    let hash = Sha1::digest(&data);
    let hex_hash = hex::encode(&hash);
    let mut encoder = ZlibEncoder::new(Vec::new(), Compression::default());
    encoder.write_all(&data)?;
    let compressed = encoder.finish()?;
    fs::create_dir_all(format!("{}/objects/{}", JIY_DIR, &hex_hash[0..2]))?;
    fs::write(
        format!("{}/objects/{}/{}", JIY_DIR, &hex_hash[0..2], &hex_hash[2..]),
        compressed,
    )?;
    Ok(hex_hash)
}

fn read_object(hash: &str) -> Result<(String, Vec<u8>), Error> {
    let path = format!("{}/objects/{}/{}", JIY_DIR, &hash[0..2], &hash[2..]);
    let data = fs::read(&path)?;
    let mut decoder = ZlibDecoder::new(&data[..]);
    let mut decompressed = Vec::new();
    decoder.read_to_end(&mut decompressed)?;
    let split_index = decompressed
        .iter()
        .position(|&b| b == 0)
        .ok_or_else(|| Error::new(std::io::ErrorKind::InvalidData, "Invalid object format"))?;
    let header = &decompressed[..split_index];
    let content = &decompressed[split_index + 1..];
    let header_str = String::from_utf8_lossy(header).to_string();
    Ok((header_str, content.to_vec()))
}

fn cmd_add(file_name: &str) -> Result<(), Error> {
    let content = fs::read(file_name)?;
    let file_hash = write_object("blob", &content)?;
    let index_path = format!("{}/index", JIY_DIR);
    let index_content = fs::read_to_string(&index_path).unwrap_or_default();
    let mut lines: Vec<String> = index_content.lines().map(String::from).collect();
    let mut found = false;
    for line in lines.iter_mut() {
        let parts: Vec<&str> = line.split_whitespace().collect();
        if parts.len() == 2 && parts[1] == file_name {
            *line = format!("{} {}", file_hash, file_name);
            found = true;
        }
    }
    if !found {
        lines.push(format!("{} {}", file_hash, file_name));
    }

    fs::write(&index_path, lines.join("\n"))?;

    Ok(())
}

fn cmd_commit(message: &str) -> Result<(), Error> {
    let index_path = format!("{}/index", JIY_DIR);
    let index_content = fs::read_to_string(&index_path)?;
    let tree_content = write_object("tree", index_content.as_bytes())?;
    let head_content = get_head_commit()?;
    let commit_content = match head_content {
        Some(hash) => format!("tree {}\nparent {}\n\n{}", tree_content, hash, message),
        None => format!("tree {}\n\n{}", tree_content, message),
    };
    let commit_hash = write_object("commit", commit_content.as_bytes())?;
    fs::write(format!("{}/refs/heads/master", JIY_DIR), commit_hash)?;
    Ok(())
}

fn cmd_log() -> Result<(), Error> {
    let curr_branch = format!("{}/refs/heads/master", JIY_DIR);
    let latest_commit = fs::read_to_string(curr_branch)?;
    let mut current_hash = latest_commit.trim().to_string();
    loop {
        let commit = parse_commit(&current_hash)?;

        println!("commit {}", current_hash);
        println!("tree {}", commit.tree);
        if let Some(ref parent) = commit.parent {
            println!("parent {}", parent);
        }
        println!("message {}", commit.message);
        println!();
        println!("-------------");

        match commit.parent {
            Some(hash) => current_hash = hash,
            None => break,
        }
    }
    Ok(())
}

fn cmd_status() -> Result<(), Error> {
    let ignore_patterns = load_ignore_patterns();
    let index_path = format!("{}/index", JIY_DIR);
    let index_content = fs::read_to_string(&index_path).unwrap_or_default();

    let committed_index = if let Some(head_hash) = get_head_commit()? {
        let commit = parse_commit(&head_hash)?;
        let (_, tree_content) = read_object(&commit.tree)?;
        String::from_utf8_lossy(&tree_content).to_string()
    } else {
        String::new()
    };

    let working_dir_files = walk_dir(".", &ignore_patterns)?;
    
    let mut tracked_files = Vec::new();
    for line in index_content.lines() {
        tracked_files.push((line[0..40].to_string(), line[41..].to_string()));
    }

    if !committed_index.is_empty() {
        for entry in working_dir_files {
            let full_path = entry.path().to_string_lossy().to_string();
            let stripped_path = full_path
                .strip_prefix("./")
                .unwrap_or(&full_path)
                .to_string();
            let content = fs::read(&stripped_path)?;
            let file_hash = hash_object("blob", &content);

            for line in index_content.lines() {
                let parts = line.split_whitespace().collect::<Vec<&str>>();
                if parts.len() == 2 && parts[1] == stripped_path {
                    if parts[0] != file_hash {
                        println!("Unstaged: {}", stripped_path);
                    }
                }
            }

            if !tracked_files.iter().any(|(_, f)| f == &stripped_path) {
                println!("Untracked: {}", stripped_path);
            }
        }

        for (index_hash, index_file) in &tracked_files {
            let committed = committed_index.lines().find(|l| l[41..] == *index_file);
            match committed {
                Some(line) => {
                    if &line[0..40] != index_hash {
                        println!("Staged: {}", index_file);
                    }
                }
                None => {
                    println!("Staged: (new file): {}", index_file);
                }
            }
        }
        Ok(())
    } else {
        for entry in working_dir_files {
            let full_path = entry.path().to_string_lossy().to_string();
            let stripped_path = full_path
                .strip_prefix("./")
                .unwrap_or(&full_path)
                .to_string();
            if !tracked_files.iter().any(|(_, f)| f == &stripped_path) {
                println!("Untracked: {}", stripped_path);
            }
        }
        for (_, index_file) in &tracked_files {
            println!("Staged: (new file): {}", index_file);
        }
        Ok(())
    }
}

fn cmd_push(dst_path: &str) -> Result<(), Error> {
    let curr_branch = format!("{}/refs/heads/master", JIY_DIR);
    let latest_commit = fs::read_to_string(curr_branch)?;
    let mut object_hashes = Vec::new();
    let mut current_hash = latest_commit.trim().to_string();
    while !current_hash.is_empty() {
        let dst_commit = format!(
            "{}/objects/{}/{}",
            dst_path,
            &current_hash[0..2],
            &current_hash[2..]
        );
        if std::path::Path::new(&dst_commit).exists() {
            break;
        }
        object_hashes.push(current_hash.clone());

        let commit = parse_commit(&current_hash)?;

        object_hashes.push(commit.tree.clone());
        let (_, tree_content) = read_object(&commit.tree)?;
        let tree_str = String::from_utf8_lossy(&tree_content);
        for line in tree_str.lines() {
            let blob_hash = &line[0..40];
            object_hashes.push(blob_hash.to_string());
        }

        match commit.parent {
            Some(hash) => current_hash = hash,
            None => break,
        }
    }
    for hash in &object_hashes {
        let src = format!("{}/objects/{}/{}", JIY_DIR, &hash[0..2], &hash[2..]);
        let dst = format!("{}/objects/{}/{}", dst_path, &hash[0..2], &hash[2..]);
        if !std::path::Path::new(&dst).exists() {
            fs::create_dir_all(format!("{}/objects/{}", dst_path, &hash[0..2]))?;
            println!("Copying {} to {}", src, dst);
            fs::copy(src, dst)?;
        }
    }

    let remote_ref = format!("{}/refs/heads/master", dst_path);
    fs::create_dir_all(format!("{}/refs/heads", dst_path))?;
    fs::write(&remote_ref, latest_commit.trim())?;

    println!("Pushed to {}", dst_path);
    Ok(())
}

fn main() -> Result<(), Error> {
    let args: Vec<String> = args().collect();
    if args.len() < 2 {
        eprintln!("No command provided for jiy");
        return Ok(());
    }

    match args[1].as_str() {
        "init" => cmd_init()?,
        "add" => {
            if args.len() < 3 {
                eprintln!("No file specified for jiy add");
                return Ok(());
            }
            for file in &args[2..] {
                cmd_add(file)?;
            }
        }
        "commit" => {
            if args.len() < 4 || args[2] != "-m" {
                eprintln!("No message specified for jiy commit");
                return Ok(());
            }
            cmd_commit(&args[3])?
        }
        "log" => cmd_log()?,
        "status" => cmd_status()?,
        "push" => {
            if args.len() < 3 {
                eprintln!("No destination specified for jiy push");
                return Ok(());
            }
            cmd_push(&args[2])?
        }
        _ => eprintln!("Invalid jiy command."),
    }
    Ok(())
}
