$ErrorActionPreference = "Stop"

Write-Host "payment-off host compile"
cargo check -p forge-admin-server --no-default-features --features orders,crm,member,profile-health,profile-worker

Write-Host "payment-on host compile"
cargo check -p forge-admin-server --no-default-features --features orders,crm,member,module-payment,payment-wechat,payment-alipay,profile-health,profile-worker

Write-Host "payment strip matrix OK"
