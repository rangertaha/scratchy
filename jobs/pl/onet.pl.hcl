job "onet.pl" {
  title       = "Onet Wiadomości"
  description = "Onet's news section, Polish general news"
  lang        = "pl"
  enabled     = false
  schedule    = "50 17 * * *"
  domains     = ["wiadomosci.onet.pl"]
  start_urls = [
    "https://wiadomosci.onet.pl/.feed",
    "https://wiadomosci.onet.pl/",
    "https://wiadomosci.onet.pl/najnowsze",
  ]

  rule {
    id            = "feed"
    hosts         = ["wiadomosci.onet.pl"]
    allow         = ["^/\\.feed$"]
    content_types = ["xml"]
  }

  rule {
    id            = "articles"
    hosts         = ["wiadomosci.onet.pl"]
    allow         = ["^/[a-z0-9-]+/[a-z0-9-]+/[a-z0-9]{7}$"]
    content_types = ["html"]
    extractors    = ["article", "comment"]
  }

  rule {
    id            = "sections"
    hosts         = ["wiadomosci.onet.pl"]
    allow         = ["^/$", "^/[a-z0-9-]+$"]
    deny          = ["^/(o-nas|szukaj|paywall|subskrypcja)$"]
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
        value    = "h1.ods-m-labeled-h1__text"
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
        value    = "article p.ods-a-lead-text"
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
        value    = "article.ods-article-body .ods-a-body-text"
        priority = 2
      }
      selector {
        kind     = "jsonld"
        value    = "$..[?(@['@type']=='NewsArticle')].articleBody"
        priority = 1
      }
    }

    prop "authors" {
      type = "list(string)"
      selector {
        kind     = "css"
        value    = "article a[href*='/autorzy/']"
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
        kind     = "jsonld"
        value    = "$..[?(@['@type']=='NewsArticle')].datePublished"
        priority = 3
        transform "date" {
          format = "%Y-%m-%dT%H:%M:%S%z"
        }
      }
      selector {
        kind     = "attr"
        value    = "time.ods-m-date-authorship__publication@datetime"
        priority = 2
        transform "date" {
          format = "%Y-%m-%dT%H:%M:%S%z"
        }
      }
      selector {
        kind     = "attr"
        value    = "meta[property='article:published_time']@content"
        priority = 1
        transform "date" {
        }
      }
    }

    prop "modified" {
      type = "date"
      selector {
        kind     = "jsonld"
        value    = "$..[?(@['@type']=='NewsArticle')].dateModified"
        priority = 3
        transform "date" {
          format = "%Y-%m-%dT%H:%M:%S%z"
        }
      }
      selector {
        kind     = "attr"
        value    = "time[class*='modification']@datetime"
        priority = 2
        transform "date" {
          format = "%Y-%m-%dT%H:%M:%S%z"
        }
      }
      selector {
        kind     = "attr"
        value    = "meta[property='article:modified_time']@content"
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
