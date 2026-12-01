use std::fs;
use std::io;
use std::path::Path;

pub fn get_all_html<P: AsRef<Path>>(dir_path: P) -> io::Result<Vec<String>> {
    let mut arr = Vec::new();

    for entry in fs::read_dir(dir_path)? {
        let entry = entry?;
        let path = entry.path();

        if path.is_file() {
            // Проверяем, что расширение — html (без учета регистра)
            if let Some(ext) = path.extension() {
                if ext.eq_ignore_ascii_case("html") {
                    if let Some(path_str) = path.to_str() {
                        arr.push(path_str.to_string());
                    }
                }
            }
        } else if path.is_dir() {
            // Рекурсивно обходим вложенные папки и добавляем результаты
            let mut sub_files = get_all_html(&path)?;
            arr.append(&mut sub_files);
        }
    }

    Ok(arr)
}
