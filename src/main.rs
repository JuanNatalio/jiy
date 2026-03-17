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

fn main() -> Result<(), Error> {
    let args: Vec<String> = args().collect();
    if args.len() < 2 {
        eprintln!("No command provided for jiy");
        return Ok(())
    }
    match args[1].as_str() {
        "init" => cmd_init()?,
        _ => eprintln!("Invalid jiy command."),
    }
    Ok(())
}
