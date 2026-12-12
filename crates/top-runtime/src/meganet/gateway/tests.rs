// SPDX-License-Identifier: MPL-2.0
use super::*;
use serde_json::{Value, json};
use std::{
    io::{BufRead, BufReader, Read, Write},
    net::{TcpListener, TcpStream},
    time::Instant,
};

const TIMEOUT: Duration = Duration::from_secs(5);

fn accept(listener: &TcpListener) -> TcpStream {
    listener.set_nonblocking(true).unwrap();
    let start = Instant::now();
    let stream = loop {
        match listener.accept() {
            Ok((stream, _)) => break stream,
            Err(error) if error.kind() == io::ErrorKind::WouldBlock => {
                assert!(start.elapsed() < TIMEOUT, "no exchange request");
                thread::sleep(Duration::from_millis(5));
            }
            Err(error) => panic!("accept failed: {error}"),
        }
    };
    stream.set_nonblocking(false).unwrap();
    stream.set_read_timeout(Some(TIMEOUT)).unwrap();
    stream
}

fn read_post(listener: &TcpListener) -> (TcpStream, Value) {
    let mut stream = accept(listener);
    let mut reader = BufReader::new(&mut stream);
    let mut line = String::new();
    reader.read_line(&mut line).unwrap();
    assert_eq!(line, "POST /v1/exchange HTTP/1.1\r\n");
    let (mut length, mut agent, mut content_type) = (None, false, false);
    loop {
        line.clear();
        assert_ne!(reader.read_line(&mut line).unwrap(), 0);
        if line == "\r\n" {
            break;
        }
        let (key, value) = line.trim_end().split_once(": ").unwrap();
        match key.to_ascii_lowercase().as_str() {
            "content-length" => length = Some(value.parse::<usize>().unwrap()),
            "user-agent" => agent = value == USER_AGENT,
            "content-type" => content_type = value == "application/json",
            _ => {}
        }
    }
    assert!(agent && content_type);
    let mut body = vec![0; length.unwrap()];
    reader.read_exact(&mut body).unwrap();
    (stream, serde_json::from_slice(&body).unwrap())
}

fn reply(mut stream: TcpStream, status: &str, body: &Value) {
    let body = body.to_string();
    write!(
        stream,
        "HTTP/1.1 {status}\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}",
        body.len()
    )
    .unwrap();
}

fn receive(connection: &Connection) -> Vec<u8> {
    match connection.output.recv_timeout(TIMEOUT).unwrap() {
        Output::Bytes(bytes) => bytes,
        Output::Connected => panic!("unexpected connect notification"),
        Output::Ended(reason) => panic!("gateway ended: {reason}"),
    }
}

#[test]
fn login_and_http_exchange_with_duplex_batching_and_acknowledgment() {
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let connection =
        Connection::start(&format!("HtTp://{}/", listener.local_addr().unwrap())).unwrap();
    let mut stream = accept(&listener);
    let mut reader = BufReader::new(&mut stream);
    let mut line = String::new();
    reader.read_line(&mut line).unwrap();
    assert_eq!(line, "GET /v1/health HTTP/1.1\r\n");
    while line != "\r\n" {
        line.clear();
        assert_ne!(reader.read_line(&mut line).unwrap(), 0);
    }
    assert!(matches!(
        connection.output.try_recv(),
        Err(mpsc::TryRecvError::Empty)
    ));
    reply(
        stream,
        "200 OK",
        &json!({"ok":true,"service":"meganet","v":1}),
    );
    assert!(matches!(
        connection.output.recv_timeout(TIMEOUT),
        Ok(Output::Connected)
    ));
    assert_eq!(receive(&connection), b"\r\nMEGA NET\r\n\r\nlogin: ");
    connection.send(b"\r\nwrong\rwrong\rmeganet\r\nguerta\rnoiseMAUR".to_vec());
    assert_eq!(receive(&connection), b"\r\nlogin: ");
    assert_eq!(receive(&connection), b"\r\nPassword: ");
    assert_eq!(receive(&connection), b"\r\nLogin incorrect\r\nlogin: ");
    assert_eq!(receive(&connection), b"\r\nPassword: ");
    connection.send(b"ICIO".to_vec());
    assert_eq!(receive(&connection), [ACK]);
    connection.send(vec![0, 0x10, 0x10]);
    assert_eq!(receive(&connection), [ACK]);

    let (first, request) = read_post(&listener);
    assert_eq!(request, json!({"v":1,"state":null,"acked":null,"data":""}));
    // Both frames get ACKed before the first HTTP response exists.
    connection.send(vec![2, 1, 0, b'a', 98, 0, 3, 2, 1, 1, b'b', 100, 0, 3]);
    assert_eq!(receive(&connection), [ACK]);
    assert_eq!(receive(&connection), [ACK]);
    reply(
        first,
        "200 OK",
        &json!({
            "state":"first","response":1,"data":STANDARD.encode([b'x'; 128]),"hangup":false
        }),
    );
    let frame = receive(&connection);
    assert_eq!(&frame[..3], &[2, 127, 0]);
    assert_eq!(&frame[3..130], &[b'x'; 127]);
    assert_eq!(&frame[130..], &[0x3c, 0x07, 3]);
    connection.send(vec![ACK]);
    assert_eq!(receive(&connection), [2, 1, 1, b'x', 0, 122, 3]);
    // The next HTTP request cannot start until this last frame is ACKed.
    assert!(matches!(listener.accept(), Err(error) if error.kind() == io::ErrorKind::WouldBlock));
    connection.send(vec![ACK]);

    let (second, request) = read_post(&listener);
    assert_eq!(
        request,
        json!({"v":1,"state":"first","acked":1,"data":"YWI="})
    );
    connection.send(vec![2, 1, 2, b'c', 102, 0, 3]);
    assert_eq!(receive(&connection), [ACK]);
    reply(
        second,
        "200 OK",
        &json!({"state":"second","response":2,"data":"","hangup":false}),
    );

    let (third, request) = read_post(&listener);
    assert_eq!(
        request,
        json!({"v":1,"state":"second","acked":1,"data":"Yw=="})
    );
    reply(
        third,
        "200 OK",
        &json!({"state":"third","response":3,"data":"","hangup":true}),
    );
    assert!(matches!(
        connection.output.recv_timeout(TIMEOUT).unwrap(),
        Output::Ended(reason) if reason == "gateway hung up"
    ));
}

#[test]
fn server_errors_retry_the_same_request() {
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let endpoint = endpoint(
        &format!("http://{}", listener.local_addr().unwrap()),
        "exchange",
    )
    .unwrap();
    let fake_server = thread::spawn(move || {
        for attempt in 0..4 {
            let (stream, request) = read_post(&listener);
            assert_eq!(
                request,
                json!({"v":1,"state":"saved","acked":12,"data":"YQ=="})
            );
            reply(
                stream,
                "503 Service Unavailable",
                &json!({"attempt":attempt}),
            );
        }
    });
    let agent: ureq::Agent = ureq::Agent::config_builder()
        .user_agent(USER_AGENT)
        .proxy(None)
        .timeout_global(Some(TIMEOUT))
        .build()
        .into();
    let result = exchange(
        &agent,
        &endpoint,
        &Request {
            v: 1,
            state: Some("saved"),
            acked: Some(12),
            data: "YQ==".into(),
        },
        &AtomicBool::new(false),
    );
    assert!(matches!(
        result.err().unwrap().downcast_ref::<ureq::Error>(),
        Some(ureq::Error::StatusCode(503))
    ));
    fake_server.join().unwrap();
}

#[test]
fn endpoint_allows_https_and_loopback_http() {
    assert_eq!(
        endpoint(super::super::DEFAULT_SERVER, "exchange").unwrap(),
        "https://meganet.topemu.org/v1/exchange"
    );
    assert!(endpoint("http://[::1]:8787", "health").is_ok());
    assert!(endpoint("http://example.com", "exchange").is_err());
    assert!(endpoint("https://example.com/?q=1", "exchange").is_err());
}
