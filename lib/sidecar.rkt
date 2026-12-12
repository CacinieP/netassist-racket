#lang racket

(require json
         racket/async-channel
         racket/file
         racket/port)

(provide start-sidecar!
         stop-sidecar!
         sidecar-running?
         sidecar-call
         sidecar-path
         sidecar-error?
         sidecar-error-code)
(struct sidecar-error exn:fail (code process)
  #:transparent)

(define current-process #f)
(define current-reader #f)
(define current-output #f)
(define current-input #f)
(define current-error #f)
(define pending (make-hash))
(define request-lock (make-semaphore 1))
(define next-id 0)

(define (find-executable)
  (define executable (find-system-path 'exec-file))
  (define beside-executable
    (if (or (string? executable) (path? executable))
        (list (build-path (path-only executable) "netassist-sidecar"))
        '()))
  (or (getenv "NETASSIST_SIDECAR")
       (for/first ([candidate (in-list
                              (append beside-executable
                                      '("build/netassist-sidecar"
                                        "sidecar/target/release/netassist-sidecar"
                                        "sidecar/target/debug/netassist-sidecar")))]
                   #:when (file-exists? candidate))
         candidate)
       #f))
(define (resolve-sidecar-path)
  (define configured (getenv "NETASSIST_SIDECAR"))
  (cond
    [configured
     (unless (file-exists? configured)
       (error 'start-sidecar! "NETASSIST_SIDECAR does not exist: ~a" configured))
     configured]
    [(find-executable) => values]
    [else #f]))

(define (sidecar-path)
  (resolve-sidecar-path))

(define (fail-all! reason)
  ;; Detach the waiters before publishing EOF so a shutdown response already
  ;; queued for a caller cannot leave the reader blocked on an unbuffered put.
  (define waiting pending)
  (set! pending (make-hash))
  (for ([(id channel) (in-hash waiting)])
    (async-channel-put channel (hasheq 'ok #f 'id id
                                'error (hasheq 'code "sidecar_unavailable"
                                               'message reason)))))

(define (reader-loop input)
  (with-handlers ([exn:fail? (lambda (error)
                             (fail-all! (exn-message error)))])
    (let loop ()
      (define value (read-json input))
      (cond
        [(eof-object? value) (fail-all! "sidecar closed stdout")]
        [(hash? value)
         (define id (hash-ref value 'id #f))
         (define channel (and id (hash-ref pending id #f)))
         (when channel (async-channel-put channel value))
         (loop)]
        [else (loop)]))))

(define (spawn! path command-prefix)
  (define ports
    (if command-prefix
        (call-with-values
         (lambda () (apply subprocess (append (list #f #f #f) command-prefix (list path))))
         list)
        (call-with-values (lambda () (subprocess #f #f #f path)) list)))
  (define process (first ports))
  (set! current-process process)
  (set! current-output (second ports))
  (set! current-input (third ports))
  (set! current-error (fourth ports))
  (set! current-reader
        (thread (lambda () (reader-loop current-output))))
  (when current-error
    (thread (lambda ()
              (with-handlers ([exn:fail? void])
                (let loop ()
                  (define char (read-char current-error))
                   (unless (eof-object? char)
                     (write-char char current-error-port)
                     (flush-output current-error-port)
                     (loop)))))))
  process)

(define (start-sidecar! [path #f] #:command-prefix [command-prefix #f])
  (unless (sidecar-running?)
    (define resolved (or path (resolve-sidecar-path)))
    (unless resolved
      (error 'start-sidecar! "Rust sidecar not found; set NETASSIST_SIDECAR"))
    (unless (file-exists? resolved)
      (error 'start-sidecar! "sidecar does not exist: ~a" resolved))
    (call-with-semaphore request-lock
      (lambda ()
        (unless (sidecar-running?)
          (set! pending (make-hash))
          (set! next-id 0)
          (spawn! resolved command-prefix)))))
  (void))

(define (sidecar-running?)
  (and current-process (eq? (subprocess-status current-process) 'running) #t))

(define (call-with-semaphore lock thunk)
  (dynamic-wind
   (lambda () (semaphore-wait lock))
   thunk
   (lambda () (semaphore-post lock))))

(define (sidecar-call command [arguments (hasheq)] [timeout-ms 20000])
  (call-with-semaphore
   request-lock
   (lambda ()
     (unless (sidecar-running?)
       (raise (sidecar-error "sidecar is not running" (current-continuation-marks) 'not_running #f)))
     (set! next-id (add1 next-id))
     (define id next-id)
     ; A response and a subsequent EOF notification can both be queued while
     ; the caller is being scheduled; never block the reader thread on either.
     (define reply-channel (make-async-channel 2))
     (hash-set! pending id reply-channel)
     (dynamic-wind
      void
      (lambda ()
        (define request (hash-set* arguments 'command command 'id id))
        (write-json request current-input)
        (newline current-input)
        (flush-output current-input)
        (define reply (sync/timeout (/ timeout-ms 1000.0)
                                   reply-channel))
        (unless reply
          (raise (sidecar-error "sidecar request timed out" (current-continuation-marks) 'timeout current-process)))
        (unless (hash-ref reply 'ok #f)
          (define error-info (hash-ref reply 'error (hasheq)))
          (raise (sidecar-error
                  (hash-ref error-info 'message "sidecar request failed")
                  (current-continuation-marks)
                  (hash-ref error-info 'code "sidecar_error")
                  current-process)))
        (hash-ref reply 'result (hasheq)))
      (lambda ()
        (hash-remove! pending id)
        (drain-channel reply-channel))))))

(define (drain-channel channel)
  (let loop ()
    (when (sync/timeout 0 channel) (loop))))

(define (stop-sidecar!)
  (when (sidecar-running?)
    (with-handlers ([exn:fail? void])
      (sidecar-call "shutdown" (hasheq) 1000)))
  (when current-process
    (when (sidecar-running?)
      (with-handlers ([exn:fail? void]) (subprocess-kill current-process)))
    (with-handlers ([exn:fail? void]) (subprocess-wait current-process)))
  (when current-reader (thread-wait current-reader))
  (set! current-process #f)
  (set! current-reader #f)
  (set! current-output #f)
  (set! current-input #f)
  (set! current-error #f)
  (set! pending (make-hash)))
