use std::fs::{self};
use std::io::{Error, Read, Write};
use std::env::args;
use sha1::{Sha1, Digest};
use flate2::write::ZlibEncoder;
use flate2::read::{ ZlibDecoder};
use flate2::Compression;

const JIY_DIR: &str = ".jiy";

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
    fs::write(format!("{}/objects/{}/{}", JIY_DIR, &hex_hash[0..2], &hex_hash[2..]), compressed)?;
    Ok(hex_hash)
}

fn read_object(hash: &str) -> Result<(String, Vec<u8>), Error> {
    let path = format!("{}/objects/{}/{}", JIY_DIR, &hash[0..2], &hash[2..]);
    let data = fs::read(&path)?;
    let mut decoder = ZlibDecoder::new(&data[..]);
    let mut decompressed = Vec::new();
    decoder.read_to_end(&mut decompressed)?;
    let split_index = decompressed.iter().position(|&b| b == 0).ok_or_else(|| Error::new(std::io::ErrorKind::InvalidData, "Invalid object format"))?;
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
    let head_path = format!("{}/HEAD", JIY_DIR);
    let head_content = fs::read_to_string(&head_path)?;
    let parent_hash = if head_content.starts_with("ref: ") {
        let ref_path = head_content[5..].trim();
        let ref_full_path = format!("{}/{}", JIY_DIR, ref_path);
        if let Ok(ref_content) = fs::read_to_string(&ref_full_path) {
            Some(ref_content.trim().to_string())
        } else {
            None
        }
    } else {
        None
    };
    let commit_content = match parent_hash {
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
        let (header, content) = read_object(&current_hash)?;
        if !header.starts_with("commit ") {
            break;
        }
        let content_str = String::from_utf8_lossy(&content);
        println!("commit {}", current_hash);
        println!("{}", content_str);
        println!();
        println!("-------------");
        let mut next_parent = None;
        for line in content_str.lines() {
            if line.starts_with("parent ") {
                next_parent = Some(line[7..].to_string());
                break;
            }
        }
        match next_parent {
            Some(hash) => current_hash = hash,
            None => break,
        }
    }
    Ok(())
}

fn cmd_status() -> Result<(), Error> {
    let index_path = format!("{}/index", JIY_DIR);
    let index_content = fs::read_to_string(&index_path)?;
    let head_path = format!("{}/refs/heads/master", JIY_DIR);
    let head_content = fs::read_to_string(&head_path)?;
    let (_, commit_content) = read_object(&head_content.trim())?;
    let content_str = String::from_utf8_lossy(&commit_content);
    let mut tree_hash = None;
    for line in content_str.lines() {
        if line.starts_with("tree ") {
            tree_hash = Some(line[5..].to_string());
             break;
        }
    }
    let (_, tree_content) = read_object(&tree_hash.unwrap())?;
    let committed_index = String::from_utf8_lossy(&tree_content);

    let mut tracked_files = Vec::new();
    for line in index_content.lines() {
        tracked_files.push((line[0..40].to_string(), line[41..].to_string()));
    }

    let working_dir_files = fs::read_dir(".")?;
    for entry in working_dir_files {
        let entry = entry?;
        if entry.file_type()?.is_dir() {
            continue;
        }
        let file_name = entry.file_name().into_string().unwrap();
        if file_name == ".jiy" {
            continue;
        }
        let content = fs::read(&file_name)?;
        let file_hash = write_object("blob", &content)?;

        for line in index_content.lines() {
            let parts = line.split_whitespace().collect::<Vec<&str>>();
            if parts.len() == 2 && parts[1] == file_name {
                if parts[0] != file_hash {
                    println!("Unstaged: {}", file_name);
                }
            }
        }

        if !tracked_files.iter().any(|(_, f)| f == &file_name) {
            println!("Untracked: {}", file_name);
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
}

fn main() -> Result<(), Error> {
    let args: Vec<String> = args().collect();
    if args.len() < 2 {
        eprintln!("No command provided for jiy");
        return Ok(())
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
        },
        "commit" => {
            if args.len() < 4 || args[2] != "-m" {
                eprintln!("No message specified for jiy commit");
                return Ok(());
            }
            cmd_commit(&args[3])?
        },
        "log" => cmd_log()?,
        "status" => cmd_status()?,
        _ => eprintln!("Invalid jiy command."),
    }
    Ok(())
}
