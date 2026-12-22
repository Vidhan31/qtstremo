#ifndef _RAR_GLOBAL_
#define _RAR_GLOBAL_

// Per-thread error state: RARDLL handles may be driven concurrently from
// different threads (and async wrappers move handles between threads).
#ifdef INCLUDEGLOBAL
  #define EXTVAR thread_local
#else
  #define EXTVAR extern thread_local
#endif

EXTVAR ErrorHandler ErrHandler;



#endif
