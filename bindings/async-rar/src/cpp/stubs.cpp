#include "rar.hpp"

// Per-thread Error Handler instance (matches global.hpp).
thread_local ErrorHandler ErrHandler;

// Console I/O stubs for RARDLL/SILENT mode
void OutComment(const std::wstring &Comment) {}
void SetConsoleMsgStream(MESSAGE_TYPE MsgStream) {}
void SetConsoleRedirectCharset(RAR_CHARSET RedirectCharset) {}
void ProhibitConsoleInput() {}
bool IsConsoleOutputPresent() { return false; }
