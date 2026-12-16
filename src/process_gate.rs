use std::io::{self, Read};

pub(crate) const RELEASE: u8 = 0xA7;

pub(crate) fn await_release(mut input: impl Read) -> io::Result<()> {
    let mut byte = [0];
    input.read_exact(&mut byte)?;
    if byte[0] != RELEASE {
        return Err(io::Error::new(
            io::ErrorKind::InvalidData,
            "Invalid process start gate",
        ));
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_explicit_release_allows_start() {
        assert!(await_release(&[][..]).is_err());
        assert!(await_release(&[0][..]).is_err());
        assert!(await_release(&[RELEASE][..]).is_ok());
    }
}
