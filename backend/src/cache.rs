use std::collections::{HashMap, HashSet};
use std::path::{Path, PathBuf};
use std::sync::{Arc, RwLock};
use std::time::SystemTime;

type Entry<T> = (SystemTime, u64, Option<Arc<T>>);

pub struct ParseCache<T> {
    map: HashMap<PathBuf, Entry<T>>,
}

impl<T> Default for ParseCache<T> {
    fn default() -> Self {
        Self {
            map: HashMap::new(),
        }
    }
}

impl<T> ParseCache<T> {
    pub fn len(&self) -> usize {
        self.map.len()
    }

    pub fn is_empty(&self) -> bool {
        self.map.is_empty()
    }
}

pub fn resolve_all<T>(
    cache: &RwLock<ParseCache<T>>,
    files: &[(PathBuf, SystemTime, u64)],
    parse: impl Fn(&Path) -> Option<T>,
) -> HashMap<PathBuf, Arc<T>> {
    let mut resolved: HashMap<PathBuf, Arc<T>> = HashMap::new();
    let mut misses: Vec<&(PathBuf, SystemTime, u64)> = Vec::new();

    {
        let c = cache.read().unwrap();
        for f in files {
            match c.map.get(&f.0) {
                Some((mt, sz, parsed)) if *mt == f.1 && *sz == f.2 => {
                    if let Some(parsed) = parsed {
                        resolved.insert(f.0.clone(), Arc::clone(parsed));
                    }
                }
                _ => misses.push(f),
            }
        }
    }

    let mut fresh = Vec::new();
    for (path, mtime, size) in misses {
        fresh.push((path.clone(), *mtime, *size, parse(path).map(Arc::new)));
    }

    {
        let scanned: HashSet<&PathBuf> = files.iter().map(|f| &f.0).collect();
        let mut c = cache.write().unwrap();
        c.map.retain(|k, _| scanned.contains(k));
        for (path, mtime, size, parsed) in fresh {
            if let Some(parsed) = &parsed {
                resolved.insert(path.clone(), Arc::clone(parsed));
            }
            c.map.insert(path, (mtime, size, parsed));
        }
    }
    resolved
}
