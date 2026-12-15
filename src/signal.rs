use sha2::{Digest, Sha256};
use std::time::{SystemTime, UNIX_EPOCH};
const BAD: &str = "Invalid connection details";
pub type Result<T> = std::result::Result<T, &'static str>;
pub fn now() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap_or_default()
        .as_secs()
}
pub fn fingerprint(sdp: &str) -> Result<&str> {
    let mut fps = sdp
        .lines()
        .filter_map(|s| s.strip_prefix("a=fingerprint:sha-256 "));
    let first = fps.next().ok_or(BAD)?;
    if first.len() != 95 || fps.any(|f| f != first) {
        return Err(BAD);
    }
    Ok(first)
}
pub fn code(a: &str, b: &str) -> Result<String> {
    let mut x = [fingerprint(a)?, fingerprint(b)?];
    x.sort();
    let h = Sha256::digest(x.concat().as_bytes());
    Ok(format!(
        "{:02X}{:02X} {:02X}{:02X} {:02X}{:02X}",
        h[0], h[1], h[2], h[3], h[4], h[5]
    ))
}
pub fn check_route(sdp: &str, assisted: bool) -> Result<()> {
    fingerprint(sdp)?;
    let mut n = 0;
    for line in sdp.lines().filter_map(|l| l.strip_prefix("a=candidate:")) {
        n += 1;
        let parts: Vec<_> = line.split_whitespace().collect();
        if parts.len() < 8 || parts[4].parse::<std::net::IpAddr>().is_err() || n > 64 {
            return Err(BAD);
        }
        if !assisted && parts[7] != "host" {
            return Err("Assisted invite. Both people must opt in first");
        }
    }
    if n == 0 {
        Err("No network route. Check the adapter or try Assisted")
    } else {
        Ok(())
    }
}
