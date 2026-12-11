#lang racket

;; Durable traffic history. Each UTC calendar day has one JSON file containing
;; all of that day's observations and the latest counter baseline per interface.
;; No sample is discarded and no traffic is inferred for unobserved intervals.

(require json
         racket/date
         racket/file
         racket/list
         racket/string)

(provide traffic-store-dir
         traffic-corruptions
         record-traffic-sample!
         traffic-summary
         traffic-samples)

;; Calendar boundaries use local-time midnight; timestamps remain epoch
;; milliseconds. The newest retained observation is the query reference point.
(define (span-cutoff timestamp-ms span)
  (define d (seconds->date (floor (/ timestamp-ms 1000))))
  (define start-date
    (case span
      [(day) d]
      [(week)
       (define days-since-monday (remainder (+ (date-week-day d) 6) 7))
       (struct-copy date d [day (- (date-day d) days-since-monday)])]
      [(month) (struct-copy date d [day 1])]
      [else (error 'span-cutoff "all has no cutoff")]))
  (* 1000 (date->seconds (struct-copy date start-date
                                   [hour 0] [minute 0] [second 0])
                         #t)))

(define file-name-regexp #px"^traffic-([0-9]{4}-[0-9]{2}-[0-9]{2})[.]json$")
(define sample-fields '(timestamp_ms rx_bps tx_bps rx_bytes tx_bytes))
(define interface-fields '(timestamp_ms rx_bytes tx_bytes))

(define (default-directory)
  (build-path (find-system-path 'home-dir) ".netassist" "traffic"))

(define (resolve-directory directory)
  (if directory
      (simplify-path (path->complete-path directory))
      (default-directory)))

;; Every public operation accepts #:directory for isolated stores and tests.
(define (traffic-store-dir #:directory [directory #f])
  (resolve-directory directory))

(define (fail message . args)
  (raise-user-error 'traffic-store (apply format message args)))

(define (immutable-hash value)
  (for/hasheq ([(key item) (in-hash value)]) (values key item)))

(define (exact-nonnegative-integer? value)
  (and (exact-integer? value) (>= value 0)))

(define (nonnegative-number? value)
  (and (real? value) (>= value 0)))

(define (utc-date timestamp-ms)
  (seconds->date (floor (/ timestamp-ms 1000)) #f))

(define (date-string date)
  (format "~a-~a-~a"
          (date-year date)
          (~r (date-month date) #:min-width 2 #:pad-string "0")
          (~r (date-day date) #:min-width 2 #:pad-string "0")))

(define (date-file directory date)
  (build-path directory (format "traffic-~a.json" date)))

(define (validate-interface interface)
  (unless (or (eq? interface 'none)
              (and (string? interface) (not (string=? interface ""))))
    (fail "default_gateway.interface must be a nonempty string or null"))
  interface)

;; Prefix real names so an interface literally named "none" cannot collide with
;; the reserved baseline used when a snapshot has no default gateway.
(define (interface-key interface)
  (if (eq? interface 'none)
      'none
      (string->symbol (string-append "interface:" interface))))

(define (parse-snapshot snapshot)
  (unless (hash? snapshot) (fail "snapshot must be a hash"))
  (define timestamp (hash-ref snapshot 'timestamp_ms #f))
  (unless (exact-nonnegative-integer? timestamp)
    (fail "snapshot.timestamp_ms must be a nonnegative exact integer"))
  (define traffic (hash-ref snapshot 'traffic #f))
  (unless (hash? traffic) (fail "snapshot.traffic must be a hash"))
  (define rx (hash-ref traffic 'rx_bytes #f))
  (define tx (hash-ref traffic 'tx_bytes #f))
  (unless (exact-nonnegative-integer? rx)
    (fail "snapshot.traffic.rx_bytes must be a nonnegative exact integer"))
  (unless (exact-nonnegative-integer? tx)
    (fail "snapshot.traffic.tx_bytes must be a nonnegative exact integer"))
  (define gateway (hash-ref snapshot 'default_gateway #f))
  (define interface
    (if gateway
        (begin
          (unless (hash? gateway)
            (fail "snapshot.default_gateway must be a hash or null"))
          (validate-interface (hash-ref gateway 'interface #f)))
        'none))
  (values timestamp rx tx interface))

(define (read-file path)
  (with-handlers ([exn:fail?
                   (lambda (error)
                     (fail "cannot read traffic file ~a: ~a"
                           path (exn-message error)))])
    (call-with-input-file path read-json)))

(define (valid-sample? sample)
  (and (hash? sample)
       (andmap (lambda (field) (hash-has-key? sample field)) sample-fields)
       (exact-nonnegative-integer? (hash-ref sample 'timestamp_ms #f))
       (nonnegative-number? (hash-ref sample 'rx_bps #f))
       (nonnegative-number? (hash-ref sample 'tx_bps #f))
       (exact-nonnegative-integer? (hash-ref sample 'rx_bytes #f))
       (exact-nonnegative-integer? (hash-ref sample 'tx_bytes #f))))

(define (valid-baseline? baseline)
  (and (hash? baseline)
       (andmap (lambda (field)
                 (exact-nonnegative-integer? (hash-ref baseline field #f)))
               interface-fields)))

(define (validate-day path date raw)
  (unless (hash? raw)
    (fail "traffic file ~a must contain a JSON object" path))
  (unless (equal? (hash-ref raw 'version #f) 1)
    (fail "traffic file ~a has an unsupported or missing version" path))
  (unless (equal? (hash-ref raw 'date #f) date)
    (fail "traffic file ~a has a mismatched date" path))
  (define baselines (hash-ref raw 'interfaces #f))
  (unless (and (hash? baselines)
               (andmap (lambda (entry)
                         (and (symbol? (car entry)) (valid-baseline? (cdr entry))))
                       (hash->list baselines)))
    (fail "traffic file ~a has invalid interface baselines" path))
  (define samples (hash-ref raw 'samples #f))
  (unless (and (list? samples) (andmap valid-sample? samples))
    (fail "traffic file ~a has invalid samples" path))
  (define timestamps (map (lambda (sample) (hash-ref sample 'timestamp_ms)) samples))
  (unless (equal? timestamps (sort timestamps <))
    (fail "traffic file ~a samples are not chronological" path))
  (list date baselines samples))

(define (day-files directory)
  (if (directory-exists? directory)
      (sort
       (for/list ([name (in-list (directory-list directory))]
                  #:when (regexp-match? file-name-regexp name))
         (define match (regexp-match file-name-regexp name))
         (cons (cadr match) (build-path directory name)))
       string<? #:key car)
      '()))

(define (corrupt-backup directory source)
  (define prefix (string-append (path->string (file-name-from-path source)) ".corrupt"))
  (for/first ([name (in-list (directory-list directory))]
              #:when (and (string-prefix? (path->string name) prefix)
                          (file-exists? (build-path directory name))))
    (build-path directory name)))

(define (quarantine-copy directory source)
  (define (with-suffix suffix)
    (build-path (path-only source)
                (string-append (path->string (file-name-from-path source)) suffix)))
  (define backup
    (let loop ([candidate (with-suffix ".corrupt")] [index 0])
      (if (file-exists? candidate)
          (loop (with-suffix (format ".corrupt-~a" (add1 index)))
                (add1 index))
          candidate)))
  ;; Never truncate or replace the source. A separate byte-for-byte copy makes
  ;; the skipped day diagnosable and recoverable without silently losing it.
  (copy-file source backup)
  backup)

(define (scan-days directory)
  (define valid '())
  (define corruptions '())
  (for ([entry (in-list (day-files directory))])
    (define source (cdr entry))
    (define existing-backup (corrupt-backup directory source))
    (cond
      [existing-backup
       (set! corruptions
             (cons (hasheq 'file source 'backup existing-backup
                           'message "corrupted daily file skipped; backup available")
                   corruptions))]
      [else
       (define result
         (with-handlers ([exn:fail:user?
                          (lambda (error)
                            (define backup (quarantine-copy directory source))
                            (eprintf "WARNING: skipping corrupted traffic file ~a; backup ~a: ~a\n"
                                     source backup (exn-message error))
                            (set! corruptions
                                  (cons (hasheq 'file source 'backup backup
                                                'message (exn-message error))
                                        corruptions))
                            #f)])
           (validate-day source (car entry) (read-file source))))
       (when result (set! valid (cons result valid)))]))
  (values (reverse valid) (reverse corruptions)))

(define (read-days directory)
  (define-values (days corruptions) (scan-days directory))
  (void corruptions)
  days)

(define (traffic-corruptions #:directory [directory #f])
  (define-values (days corruptions) (scan-days (resolve-directory directory)))
  (void days)
  corruptions)

(define (day-samples day) (caddr day))

(define (last-timestamp day)
  (define samples (day-samples day))
  (if (null? samples) #f (hash-ref (last samples) 'timestamp_ms)))

(define (atomic-write-json! path value)
  (make-directory* (path-only path))
  ;; The standard helper writes beside the destination and renames only after
  ;; a successful close, preserving any existing file when rendering fails.
  (call-with-atomic-output-file
   path
   (lambda (output temporary)
     (write-json value output)
     (newline output))))

(define (rate delta elapsed)
  (if (and elapsed (> elapsed 0))
      (let ([exact-rate (/ (* 8000 delta) elapsed)])
        ;; The JSON library accepts exact integers and inexact real numbers.
        (if (exact-integer? exact-rate) exact-rate (exact->inexact exact-rate)))
      0))

(define (record-traffic-sample! snapshot #:directory [directory #f])
  (define-values (timestamp rx tx interface) (parse-snapshot snapshot))
  (define directory* (resolve-directory directory))
  (define date (date-string (utc-date timestamp)))
  (define-values (days corruptions) (scan-days directory*))
  (when (for/first ([entry (in-list corruptions)]
                    #:when (equal? (hash-ref entry 'file)
                                   (date-file directory* date)))
          entry)
    (fail "refusing to overwrite corrupted traffic file ~a; restore or move it first"
          (date-file directory* date)))
  (define current
    (for/first ([day (in-list days)] #:when (equal? (car day) date)) day))
  (define previous
    (for/last ([day (in-list days)] #:when (string<? (car day) date)) day))
  (when (and current (last-timestamp current)
             (> (last-timestamp current) timestamp))
    (fail "timestamp ~a precedes an existing sample in ~a" timestamp date))
  (when (and previous (last-timestamp previous)
             (> (last-timestamp previous) timestamp))
    (fail "timestamp ~a precedes a sample in a later file" timestamp))
  (when (and (not current)
             (for/or ([day (in-list days)] #:when (string>? (car day) date))
               (or (last-timestamp day) 0)))
    (fail "timestamp ~a precedes existing later history" timestamp))
  (define baselines
    (if current
        (immutable-hash (cadr current))
        (if previous (immutable-hash (cadr previous)) (hasheq))))
  (define key (interface-key interface))
  (define baseline (hash-ref baselines key #f))
  (define reset?
    (and baseline
         (or (< rx (hash-ref baseline 'rx_bytes))
             (< tx (hash-ref baseline 'tx_bytes)))))
  (define elapsed (and baseline (not reset?)
                      (- timestamp (hash-ref baseline 'timestamp_ms))))
  (define rx-delta (if elapsed (- rx (hash-ref baseline 'rx_bytes)) 0))
  (define tx-delta (if elapsed (- tx (hash-ref baseline 'tx_bytes)) 0))
  (define sample
    (hasheq 'timestamp_ms timestamp
            'rx_bytes rx-delta
            'tx_bytes tx-delta
            'rx_bps (rate rx-delta elapsed)
            'tx_bps (rate tx-delta elapsed)))
  (define new-baseline
    (hasheq 'timestamp_ms timestamp 'rx_bytes rx 'tx_bytes tx))
  (define samples (if current (day-samples current) '()))
  (atomic-write-json!
   (date-file directory* date)
   (hasheq 'version 1
           'date date
           'interfaces (hash-set baselines key new-baseline)
           'samples (append samples (list sample))))
  sample)

(define (validate-span span)
  (unless (memq span '(day week month all))
    (fail "span must be day, week, month, or all"))
  span)

(define (all-samples directory)
  (sort (append-map day-samples (read-days (resolve-directory directory)))
        < #:key (lambda (sample) (hash-ref sample 'timestamp_ms))))

(define (select-samples samples span)
  (validate-span span)
  (define timestamps (map (lambda (sample) (hash-ref sample 'timestamp_ms)) samples))
  (if (or (null? timestamps) (eq? span 'all))
      samples
      (let* ([end (apply max timestamps)]
             [cutoff (span-cutoff end span)]
             [selected (filter (lambda (sample)
                                 (>= (hash-ref sample 'timestamp_ms) cutoff))
                               samples)]
             ;; The first observation of an interval crossing a period boundary
             ;; only establishes a baseline; no part of that interval is guessed.
             [before? (and (not (null? selected))
                           (for/first ([sample (in-list samples)]
                                       #:when (< (hash-ref sample 'timestamp_ms) cutoff))
                             #t))])
        (if before?
            (cons (hash-set (hash-set (hash-set (hash-set
                                      (immutable-hash (first selected))
                                      'rx_bytes 0) 'tx_bytes 0) 'rx_bps 0) 'tx_bps 0)
                  (rest selected))
            selected))))

(define (traffic-samples [span 'all] #:directory [directory #f])
  (select-samples (all-samples directory) span))

(define (traffic-summary [span 'all] #:directory [directory #f])
  (define samples (select-samples (all-samples directory) span))
  (define (total field)
    (apply + (map (lambda (sample) (hash-ref sample field)) samples)))
  (define timestamps (map (lambda (sample) (hash-ref sample 'timestamp_ms)) samples))
  (hasheq 'rx_bytes (total 'rx_bytes)
          'tx_bytes (total 'tx_bytes)
          'sample_count (length samples)
          'start_time (if (null? timestamps) #f (apply min timestamps))
          'end_time (if (null? timestamps) #f (apply max timestamps))))
