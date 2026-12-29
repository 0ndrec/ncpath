// The page's worker: does the jobs of job.js, one at a time. The page ends it
// to stop a job.
import { doJob } from './job.js';

self.addEventListener('message', (e) => doJob(e.data, (message) => self.postMessage(message)));
