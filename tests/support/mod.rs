#![allow(dead_code)]

pub mod driver;
pub mod mail_server;
pub mod uia;

use base64::{Engine as _, engine::general_purpose::STANDARD};

/// 构造一封标准的 UTF-8 纯文本 RFC 5322 测试邮件。
pub fn sample_plain_eml(
    message_id: &str,
    from: &str,
    to: &str,
    subject: &str,
    body: &str,
) -> Vec<u8> {
    format!(
        "Message-ID: <{message_id}>\r\n\
         Date: Thu, 24 Dec 2026 10:00:00 +0800\r\n\
         From: {from}\r\n\
         To: {to}\r\n\
         Subject: {subject}\r\n\
         MIME-Version: 1.0\r\n\
         Content-Type: text/plain; charset=utf-8\r\n\
         Content-Transfer-Encoding: 8bit\r\n\
         \r\n\
         {body}\r\n"
    )
    .into_bytes()
}

/// 构造一封带附件的 `multipart/mixed` 测试邮件。
pub fn sample_attachment_eml(
    message_id: &str,
    from: &str,
    to: &str,
    subject: &str,
    body: &str,
    filename: &str,
    file_bytes: &[u8],
) -> Vec<u8> {
    let b64 = STANDARD.encode(file_bytes);
    format!(
        "Message-ID: <{message_id}>\r\n\
         Date: Thu, 24 Dec 2026 10:05:00 +0800\r\n\
         From: {from}\r\n\
         To: {to}\r\n\
         Subject: {subject}\r\n\
         MIME-Version: 1.0\r\n\
         Content-Type: multipart/mixed; boundary=\"posta-e2e-boundary\"\r\n\
         \r\n\
         --posta-e2e-boundary\r\n\
         Content-Type: text/plain; charset=utf-8\r\n\
         Content-Transfer-Encoding: 8bit\r\n\
         \r\n\
         {body}\r\n\
         --posta-e2e-boundary\r\n\
         Content-Type: application/pdf; name=\"{filename}\"\r\n\
         Content-Disposition: attachment; filename=\"{filename}\"\r\n\
         Content-Transfer-Encoding: base64\r\n\
         \r\n\
         {b64}\r\n\
         --posta-e2e-boundary--\r\n"
    )
    .into_bytes()
}
