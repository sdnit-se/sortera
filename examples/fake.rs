#![allow(clippy::unwrap_used, clippy::expect_used, dead_code)]

#[path = "../tests/it/fake.rs"]
mod fake;

#[tokio::main]
async fn main() {
    let mut mails = fake::fixtures("first");
    mails.extend(fake::fixtures("second"));
    mails.extend(fake::fixtures("fresh"));
    println!("{}", fake::Fake::new(mails).serve().await);
    std::future::pending::<()>().await;
}
