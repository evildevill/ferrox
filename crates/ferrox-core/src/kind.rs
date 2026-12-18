//! File families, from the extension. They pick the icon and fill the Kind column; opening a file
//! uses the real MIME database (`ferrox_fs::apps`), not this table.

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum FileKind {
    Folder,
    Image,
    Video,
    Audio,
    Archive,
    Document,
    Spreadsheet,
    Presentation,
    Pdf,
    Code,
    Text,
    Font,
    Executable,
    DiskImage,
    /// A file or folder sealed under a PIN (`ferrox_fs::vault`).
    Locked,
    Other,
}

/// The extension of locked items.
pub const LOCKED_EXT: &str = "ferrox-lock";

impl FileKind {
    pub fn from_name(name: &str) -> Self {
        let lower = name.to_lowercase();
        // Compound archive suffixes first: "x.tar.gz" is an archive, not "gz".
        for suffix in [".tar.gz", ".tar.xz", ".tar.zst", ".tar.bz2"] {
            if lower.ends_with(suffix) {
                return FileKind::Archive;
            }
        }
        let ext = crate::names::split_ext(&lower).1.to_string();
        Self::from_ext(&ext)
    }

    pub fn from_ext(ext: &str) -> Self {
        use FileKind::*;
        match ext {
            "png" | "jpg" | "jpeg" | "gif" | "webp" | "bmp" | "tif" | "tiff" | "ico" | "svg" | "avif" | "heic" | "jxl" | "raw" | "cr2"
            | "nef" | "arw" | "dng" | "xcf" | "psd" => Image,
            "mp4" | "mkv" | "webm" | "avi" | "mov" | "wmv" | "flv" | "m4v" | "mpg" | "mpeg" | "3gp" | "ogv" => Video,
            "mp3" | "flac" | "wav" | "ogg" | "oga" | "opus" | "m4a" | "aac" | "wma" | "aiff" | "mid" | "midi" => Audio,
            "zip" | "7z" | "rar" | "tar" | "gz" | "tgz" | "xz" | "txz" | "bz2" | "zst" | "lz" | "lzma" | "cab" | "deb" | "rpm" | "apk"
            | "jar" | "war" => Archive,
            "doc" | "docx" | "odt" | "rtf" | "pages" | "epub" => Document,
            "xls" | "xlsx" | "ods" | "csv" | "tsv" | "numbers" => Spreadsheet,
            "ppt" | "pptx" | "odp" | "key" => Presentation,
            "pdf" => Pdf,
            "rs" | "c" | "h" | "cpp" | "cc" | "hpp" | "py" | "js" | "mjs" | "ts" | "tsx" | "jsx" | "go" | "java" | "kt" | "rb" | "php"
            | "cs" | "swift" | "lua" | "sh" | "bash" | "zsh" | "fish" | "pl" | "r" | "scala" | "dart" | "zig" | "nim" | "hs" | "ex"
            | "exs" | "erl" | "clj" | "vue" | "svelte" | "html" | "htm" | "css" | "scss" | "sass" | "less" | "sql" | "json" | "yaml"
            | "yml" | "toml" | "xml" | "ini" | "cfg" | "conf" | "lock" | "gradle" | "cmake" | "mk" | "dockerfile" | "nix" => Code,
            "txt" | "md" | "markdown" | "rst" | "log" | "nfo" | "org" | "tex" => Text,
            "ttf" | "otf" | "woff" | "woff2" => Font,
            "appimage" | "run" | "bin" | "exe" | "msi" | "flatpakref" | "desktop" => Executable,
            "iso" | "img" | "qcow2" | "vdi" | "vmdk" | "dmg" => DiskImage,
            LOCKED_EXT => Locked,
            _ => Other,
        }
    }

    /// What the Kind column says.
    pub fn label(self) -> &'static str {
        use FileKind::*;
        match self {
            Folder => "Folder",
            Image => "Image",
            Video => "Video",
            Audio => "Audio",
            Archive => "Archive",
            Document => "Document",
            Spreadsheet => "Spreadsheet",
            Presentation => "Presentation",
            Pdf => "PDF document",
            Code => "Source code",
            Text => "Text",
            Font => "Font",
            Executable => "Program",
            DiskImage => "Disk image",
            Locked => "Locked item",
            Other => "File",
        }
    }

    /// Small text files we can show in the preview pane.
    pub fn is_textual(self) -> bool {
        matches!(self, FileKind::Code | FileKind::Text)
    }

    /// Formats the `image` crate can decode for thumbnails and previews.
    pub fn is_decodable_image(ext: &str) -> bool {
        matches!(ext, "png" | "jpg" | "jpeg" | "gif" | "webp" | "bmp" | "tif" | "tiff" | "ico")
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn families() {
        assert_eq!(FileKind::from_name("a.tar.gz"), FileKind::Archive);
        assert_eq!(FileKind::from_name("Main.RS"), FileKind::Code);
        assert_eq!(FileKind::from_name("IMG_001.JPG"), FileKind::Image);
        assert_eq!(FileKind::from_name("README"), FileKind::Other);
        assert_eq!(FileKind::from_name(".bashrc"), FileKind::Other);
        assert_eq!(FileKind::from_name("Locked-3f9a2c.ferrox-lock"), FileKind::Locked);
    }
}
