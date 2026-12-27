#[derive(Debug, Clone)]
pub struct Endpoints {
    pub(crate) authorize: String,
    pub(crate) token: String,
    pub(crate) revoke: String,
    pub(crate) files: String,
    pub(crate) upload: String,
    pub(crate) upload_origin: String,
    pub(crate) calendar: String,
    pub(crate) secure: bool,
}

impl Endpoints {
    pub fn google() -> Self {
        Self {
            authorize: "https://accounts.google.com/o/oauth2/v2/auth".to_owned(),
            token: "https://oauth2.googleapis.com/token".to_owned(),
            revoke: "https://oauth2.googleapis.com/revoke".to_owned(),
            files: "https://www.googleapis.com/drive/v3/files".to_owned(),
            upload: "https://www.googleapis.com/upload/drive/v3/files".to_owned(),
            upload_origin: "https://www.googleapis.com/".to_owned(),
            calendar: "https://www.googleapis.com/calendar/v3".to_owned(),
            secure: true,
        }
    }

    #[cfg(feature = "test-endpoints")]
    pub fn loopback(port: u16) -> Self {
        let origin = format!("http://127.0.0.1:{port}");
        Self {
            authorize: format!("{origin}/o/oauth2/v2/auth"),
            token: format!("{origin}/token"),
            revoke: format!("{origin}/revoke"),
            files: format!("{origin}/drive/v3/files"),
            upload: format!("{origin}/upload/drive/v3/files"),
            upload_origin: format!("{origin}/"),
            calendar: format!("{origin}/calendar/v3"),
            secure: false,
        }
    }
}
