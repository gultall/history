The first negative driver failed before guest execution because its mutation
pattern also matched unlink guards. The replacement is now anchored to watcher
linkage. This changes only the host negative driver, so completed clean guest
qualification on 61e89b3 remains applicable. No guest failure/pass is inferred
from this host assertion failure.
