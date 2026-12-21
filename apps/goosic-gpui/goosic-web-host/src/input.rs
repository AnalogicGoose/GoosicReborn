use std::io::{self, BufRead, ErrorKind};

const MAX_FRAME: usize = 65_536;

pub(crate) fn frame(reader: &mut impl BufRead) -> io::Result<Option<Vec<u8>>> {
    let mut frame = Vec::new();
    loop {
        let available = reader.fill_buf()?;
        if available.is_empty() {
            return if frame.is_empty() {
                Ok(None)
            } else {
                Err(io::Error::new(ErrorKind::UnexpectedEof, "incomplete frame"))
            };
        }
        let newline = available.iter().position(|&byte| byte == b'\n');
        let length = newline.unwrap_or(available.len());
        if length > MAX_FRAME - frame.len() {
            return Err(io::Error::new(ErrorKind::InvalidData, "frame too large"));
        }
        frame.extend_from_slice(&available[..length]);
        let consumed = length + usize::from(newline.is_some());
        reader.consume(consumed);
        if newline.is_some() {
            return Ok(Some(frame));
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::{BufReader, Cursor};

    #[test]
    fn frames_and_clean_eof() {
        let mut reader = Cursor::new(b"\nabc\n".as_slice());
        assert_eq!(frame(&mut reader).unwrap(), Some(vec![]));
        assert_eq!(frame(&mut reader).unwrap(), Some(b"abc".to_vec()));
        assert_eq!(frame(&mut reader).unwrap(), None);
    }

    #[test]
    fn accepts_boundary_and_rejects_oversize_and_partial() {
        let mut bytes = vec![b'x'; MAX_FRAME];
        bytes.push(b'\n');
        let mut reader = BufReader::with_capacity(17, Cursor::new(bytes));
        assert_eq!(frame(&mut reader).unwrap().unwrap().len(), MAX_FRAME);
        let mut oversized = Cursor::new(vec![b'x'; MAX_FRAME + 1]);
        assert_eq!(
            frame(&mut oversized).unwrap_err().kind(),
            ErrorKind::InvalidData
        );
        let mut partial = Cursor::new(b"abc".as_slice());
        assert_eq!(
            frame(&mut partial).unwrap_err().kind(),
            ErrorKind::UnexpectedEof
        );
    }
}
