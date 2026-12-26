job "wp.pl" {
  title       = "WP Wiadomości"
  description = "Wirtualna Polska's news section, Polish general news"
  lang        = "pl"
  enabled     = false
  schedule    = "16 17 * * *"
  domains     = ["wiadomosci.wp.pl"]
  start_urls = [
    "https://wiadomosci.wp.pl/rss/aktualnosci",
    "https://wiadomosci.wp.pl/",
    "https://wiadomosci.wp.pl/najnowsze",
  ]

  rule {
    id            = "feed"
    hosts         = ["wiadomosci.wp.pl"]
    allow         = ["^/rss/aktualnosci$"]
    content_types = ["xml"]
  }

  rule {
    id            = "articles"
    hosts         = ["wiadomosci.wp.pl"]
    allow         = ["^/[a-z0-9-]+-\\d{12,}a$"]
    content_types = ["html"]
    extractors    = ["article", "comment"]
  }

  rule {
    id            = "sections"
    hosts         = ["wiadomosci.wp.pl"]
    allow         = ["^/$", "^/najnowsze$", "^/([a-z-]+/)?[a-z0-9-]+-\\d{12,}k$"]
    content_types = ["html"]
  }

  rule {
    id = "profile"
    allow = [
      "^/(author|authors|people|staff|profile|profiles|journalist|journalists|reporter|reporters|columnist|columnists|team|autor|autora|autores|auteur|auteurs|autore|autori|autoren|yazar|yazarlar|penulis|skribent|forfatter)/[^/?#]+/?$",
    ]
    content_types = ["html"]
    follow        = false
    extractor     = "person"
  }

  extractor "article" {
    extends = "article"

    prop "title" {
      selector {
        kind     = "css"
        value    = "main.wp-main-article h1"
        priority = 3
      }
      selector {
        kind     = "jsonld"
        value    = "$..[?(@['@type']=='NewsArticle')].headline"
        priority = 2
      }
      selector {
        kind     = "attr"
        value    = "meta[property='og:title']@content"
        priority = 1
      }
    }

    prop "description" {
      selector {
        kind     = "css"
        value    = "main.wp-main-article .article-lead"
        priority = 3
      }
      selector {
        kind     = "attr"
        value    = "meta[property='og:description']@content"
        priority = 2
      }
      selector {
        kind     = "attr"
        value    = "meta[name='description']@content"
        priority = 1
      }
    }

    prop "body" {
      type = "list(string)"
      selector {
        kind     = "css"
        value    = "main.wp-main-article .wp-content-text-raw p"
        priority = 2
      }
      selector {
        kind     = "css"
        value    = "main.wp-main-article article p:not(.newsletter-description)"
        priority = 1
      }
    }

    prop "authors" {
      type = "list(string)"
      selector {
        kind     = "css"
        value    = "main.wp-main-article .wp-article-author-link"
        priority = 3
      }
      selector {
        kind     = "jsonld"
        value    = "$..[?(@['@type']=='NewsArticle')].author..name"
        priority = 2
      }
      selector {
        kind     = "attr"
        value    = "meta[name='author']@content"
        priority = 1
      }
    }

    prop "published" {
      type = "date"
      selector {
        kind     = "attr"
        value    = "meta[property='article:published_time']@content"
        priority = 3
        transform "date" {
        }
      }
      selector {
        kind     = "jsonld"
        value    = "$..[?(@['@type']=='NewsArticle')].datePublished"
        priority = 2
        transform "date" {
        }
      }
      selector {
        kind     = "attr"
        value    = "time.wp-article-content-date@datetime"
        priority = 1
        transform "date" {
        }
      }
    }

    prop "modified" {
      type = "date"
      selector {
        kind     = "attr"
        value    = "meta[property='article:modified_time']@content"
        priority = 2
        transform "date" {
        }
      }
      selector {
        kind     = "jsonld"
        value    = "$..[?(@['@type']=='NewsArticle')].dateModified"
        priority = 1
        transform "date" {
        }
      }
    }
  }

  settings {
    page_limit  = 200
    depth_limit = 2
    delay       = "2s"
    per_host    = 1
  }
}
