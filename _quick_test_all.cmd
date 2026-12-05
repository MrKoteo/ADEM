@echo off
cd /d "%~dp0"

echo === Running Clippy ===
cargo clippy --all-targets
if errorlevel 1 goto :failed

echo
echo === Running Tests ===
cargo test --no-fail-fast
if errorlevel 1 goto :failed

echo
echo === All checks passed ===
pause
exit /b 0

:failed
echo
echo === FAILED ===
pause
exit /b 1
