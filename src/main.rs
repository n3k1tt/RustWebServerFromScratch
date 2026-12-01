use std::io::{Read, Write};
use std::net::{TcpListener, TcpStream};
use std::str::FromStr;
use std::sync::{Arc, Mutex, mpsc};
use std::env;

mod path_explorer;
use path_explorer::get_all_html;


type Job = Box<dyn FnOnce() + Send + 'static>;
struct Worker {
    id: usize,
    thread: std::thread::JoinHandle<()>,
}
struct ThreadPool {
    workers: Vec<Worker>,
    sender: Option<mpsc::Sender<Job>>,
}
impl ThreadPool {
    fn new(size: usize) -> ThreadPool {
        assert!(size > 0, "ThreadPool size must be greater than zero");

        let (sender, receiver) = mpsc::channel::<Job>();

        let receiver = Arc::new(Mutex::new(receiver));

        let mut workers = Vec::with_capacity(size);

        for id in 0..size {
            let receiver = Arc::clone(&receiver);

            let thread = std::thread::spawn(move || {
                loop {
                    let message = {
                        let receiver = receiver.lock().unwrap();
                        receiver.recv()
                    };

                    match message {
                        Ok(job) => {
                            job();
                        }
                        Err(_) => {
                            break;
                        }
                    };
                }
            });
            workers.push(Worker { id, thread });
        }
        ThreadPool {
            workers,
            sender: Some(sender),
        }
    }

    fn execute<F>(&self, f: F)
    where
        F: FnOnce() + Send + 'static,
    {
        let job = Box::new(f);
        self.sender.as_ref().unwrap().send(job).unwrap();
    }
}
impl Drop for ThreadPool {
    fn drop(&mut self) {
        drop(self.sender.take());

        for worker in self.workers.drain(..) {
            println!("Shutting down worker {}", worker.id);
            worker.thread.join().unwrap();
        }
    }
}

#[derive(Debug)]
struct HttpRequest {
    method: HttpMethod,
    path: String,
    version: String,
    headers: Vec<(String, String)>,
    body: String,
}

#[derive(Debug)]
struct HttpResponse {
    status_code: u16,
    reason: String,
    headers: Vec<(String, String)>,
    body: String,
}

impl HttpResponse {
    fn serialize_headers(&self) -> String{
        let mut response = format!("HTTP/1.1 {} {}\r\n", self.status_code, self.reason);
        let body_len = self.body.len();
        let mut flag = true;
        for (key, value) in &self.headers {
            response.push_str(&format!("{}: {}\r\n", key, value));
            if key.eq_ignore_ascii_case("Content-Length"){
                flag = false;
            }
        }
        if flag{
            response.push_str(&format!("{}: {}\r\n", "Content-Length", body_len));
        }
        response.push_str("\r\n");

        response
    }
}

#[derive(Debug)]
enum HttpMethod {
    Get,
    Post,
    Head,
    Options,
}
impl FromStr for HttpMethod {
    type Err = ();
    fn from_str(s: &str) -> Result<Self, Self::Err> {
        if s == "GET" {
            Ok(HttpMethod::Get)
        } else if s == "POST" {
            Ok(HttpMethod::Post)
        } else if s == "HEAD" {
            Ok(HttpMethod::Head)
        }else if s=="OPTIONS"{
            Ok(HttpMethod::Options)
        }else {
            Err(())
        }
    }
}

struct Router;
impl Router {
    fn route(request: &HttpRequest) -> HttpResponse {
        match request.path.as_str() {
            "/" => match &request.method {
                HttpMethod::Options => HttpResponse { 
                    status_code: 204, 
                    reason: "No Content".to_string(), 
                    headers: vec![(
                        "Allow".to_string(),
                        "GET, HEAD, OPTIONS".to_string(),
                    )], 
                    body: "".to_string() 
                },
                HttpMethod::Get | HttpMethod::Head => HttpResponse {
                    status_code: 200,
                    reason: "OK".to_string(),
                    headers: vec![(
                        "Content-Type".to_string(),
                        "text/plain; charset=utf-8".to_string(),
                    )],
                    body: "Home Page".to_string(),
                },
                _ => HttpResponse {
                    status_code: 405,
                    reason: "Method not allowed".to_string(),
                    headers: vec![(
                        "Content-Type".to_string(),
                        "text/plain; charset=utf-8".to_string(),
                    )],
                    body: "Method not allowed".to_string(),
                },
            },
            "/hello" => match &request.method {
                HttpMethod::Options => HttpResponse { 
                    status_code: 204, 
                    reason: "No Content".to_string(), 
                    headers: vec![(
                        "Allow".to_string(),
                        "GET, HEAD, OPTIONS".to_string(),
                    )], 
                    body: "".to_string() 
                },
                HttpMethod::Get | HttpMethod::Head => HttpResponse {
                    status_code: 200,
                    reason: "OK".to_string(),
                    headers: vec![(
                        "Content-Type".to_string(),
                        "text/plain; charset=utf-8".to_string(),
                    )],
                    body: "Hello from Rust!".to_string(),
                },
                _ => HttpResponse {
                    status_code: 405,
                    reason: "Method not allowed".to_string(),
                    headers: vec![(
                        "Content-Type".to_string(),
                        "text/plain; charset=utf-8".to_string(),
                    )],
                    body: "Method not allowed".to_string(),
                },
            },
            _ => {
                let http_response = HttpResponse {
                    status_code: 404,
                    reason: "Not Found".to_string(),
                    headers: vec![(
                        "Content-Type".to_string(),
                        "text/plain; charset=utf-8".to_string(),
                    )],
                    body: "Page not found".to_string(),
                };
                http_response
            }
        }
    }
}

fn get_header<'a>(headers: &'a [(String, String)], name: &str) -> Option<&'a str> {
    headers
        .iter()
        .find(|(k, _)| k.eq_ignore_ascii_case(name))
        .map(|(_, v)| v.as_str())
}

fn get_content_length(headers: &[(String, String)]) -> Option<usize> {
    get_header(headers, "Content-Length")?
        .trim()
        .parse::<usize>()
        .ok()
}

fn read_body(
    stream: &mut TcpStream,
    request: &mut Vec<u8>,
    body_start: usize,
    expected_length: usize,
) -> std::io::Result<()> {
    let mut buffer = [0u8; 1024];
    while request.len() - body_start < expected_length {
        let received_length = request.len() - body_start;
        let remaining = expected_length - received_length;
        let bytes_to_read = remaining.min(buffer.len());
        let bytes_read = stream.read(&mut buffer[..bytes_to_read])?;
        if bytes_read == 0 {
            return Err(std::io::Error::new(
                std::io::ErrorKind::UnexpectedEof,
                "Client closed connection before body was complete",
            ));
        }
        request.extend_from_slice(&buffer[..bytes_read]);
    }

    Ok(())
}

fn handle_connection(mut stream: TcpStream) {
    let mut request = Vec::new();
    let mut buffer = [0u8; 1024];

    'connection: loop {
        while !request.windows(4).any(|w| w == b"\r\n\r\n") {
            let bytes_read = stream
                .read(&mut buffer)
                .expect("Failed to read from stream");
            if bytes_read == 0 {
                println!("Client close connect");
                break 'connection; 
            }
            request.extend_from_slice(&buffer[..bytes_read]);
        }
        if !request.windows(4).any(|w| w == b"\r\n\r\n") {
            break 'connection;
        }

        // Запрос принят
        let request_line = request
            .windows(2)
            .position(|w| w == b"\r\n")
            .and_then(|pos| std::str::from_utf8(&request[..pos]).ok());
        let Some(line) = request_line else {
            println!("request line not found");
            return;
        };

        let mut parts = line.split_whitespace();
        let input_method = parts.next();
        let path = parts.next();
        let version = parts.next();

        let (Some(input_method), Some(path), Some(version)) = (input_method, path, version) else {
            println!("Invalid request_line");
            return;
        };
        let path = path.to_string();
        let version = version.to_string();
        let Some(end_pos) = request.windows(4).position(|w| w == b"\r\n\r\n") else {
            return;
        };

        let head = &request[..end_pos];

        let headers: Vec<(String, String)> = head
            .split(|&b| b == b'\n')
            .skip(1)
            .filter_map(|line| {
                let line = line.strip_suffix(b"\r").unwrap_or(line);
                let s = std::str::from_utf8(line).ok()?;
                let (key, value) = s.split_once(':')?;
                Some((key.trim().to_string(), value.trim().to_string()))
            })
            .collect();

        //Валидация
        let Ok(method) = input_method.parse::<HttpMethod>() else {
            println!("Неизвестный метод");
            return;
        };
        if version != "HTTP/1.1" {
            println!("Версия не поддерживается");
            return;
        }

        println!("{} {} {}", input_method, path, version);

        let body_start = end_pos + 4;
        let expected_length = get_content_length(&headers).unwrap_or(0);

        if let Err(error) = read_body(&mut stream, &mut request, body_start, expected_length) {
            println!("Failed to read body {error}");
            return;
        }

        let body_end = body_start + expected_length;
        let body = &request[body_start..body_end];
        let Ok(body_string) = std::str::from_utf8(body) else {
            return;
        };

        let http_request = HttpRequest {
            method,
            path: path,
            version: version,
            headers,
            body: body_string.to_string(),
        };
        let connection = get_header(&http_request.headers, "Connection");

        let should_close = connection
            .map(|value| {
                value
                    .split(',')
                    .any(|token| token.trim().eq_ignore_ascii_case("close"))
            })
            .unwrap_or(false);
        println!("{:?}", http_request.body);

        println!("{:?}", http_request);
        println!("{:?}", get_header(&http_request.headers, "Host"));
        println!("{:?}", request);

        let mut http_response = Router::route(&http_request);
        let connection_value = if should_close {
            "close"
        } else {
            "keep-alive"
        };
        http_response.headers.push(("Connection".to_string(), connection_value.to_string()));
        let mut response = http_response.serialize_headers();
        if !matches!(http_request.method, HttpMethod::Head){
            response.push_str(&http_response.body);
        }

        stream
            .write_all(response.as_bytes())
            .expect("Failed to write response");
        request.drain(..body_end);
        if should_close {
            println!("Client required connection close");
            break 'connection;
        }
    }
}
fn main() {
     let files = get_all_html("/Users/nikitashilnikov/code/HTTP/www-data").unwrap();
    println!("{:?}", files);
    let args: Vec<String> = env::args().collect();
    let port = &args[1].to_string();
    println!("{:?}", port);
    let listener = TcpListener::bind(format!("127.0.0.1:{}", port)).expect("Failed to bind address");
    println!("Server listened on {}", port);
    let pool = ThreadPool::new(8);
    loop {
        let (stream, address) = listener.accept().expect("Failed to accept");

        println!("new connection {}", address);
        pool.execute(move || {
            handle_connection(stream);
        });
    }
}


