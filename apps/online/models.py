from django.db import models
from django.contrib.auth.models import User


class Category(models.Model):
    name = models.CharField(max_length=130)
    description = models.CharField(max_length=250, blank=True)

    # Metadata
    created = models.DateTimeField(auto_now_add=True)
    updated = models.DateTimeField(auto_now=True)
    deleted = models.BooleanField(default=False)

    def __str__(self):
        return self.name

    class Meta:
        verbose_name_plural = "Categories"


class Domain(models.Model):
    # Details
    name = models.CharField(max_length=30, blank=True, null=True)
    url = models.URLField(max_length=250)
    type = models.ManyToManyField(Category, blank=True)
    description = models.CharField(max_length=250, blank=True)

    # Metadata
    created = models.DateTimeField(auto_now_add=True)
    updated = models.DateTimeField(auto_now=True)
    deleted = models.BooleanField(default=False)

    def __str__(self):
        return self.name


class ProfileUrl(models.Model):
    domain = models.ForeignKey(Domain, on_delete=models.DO_NOTHING)
    url = models.CharField('URL Regex', max_length=250)

    def __str__(self):
        return self.url


class Profile(models.Model):
    domain = models.ForeignKey(Domain, on_delete=models.DO_NOTHING)
    person = models.ForeignKey('people.Person', blank=True, null=True, on_delete=models.DO_NOTHING)

    # image
    username = models.CharField(max_length=130, blank=True, null=True)
    email = models.CharField(max_length=130, blank=True, null=True)
    password = models.CharField(max_length=130, blank=True, null=True)

    first_name = models.CharField(max_length=30, blank=True, null=True)
    middle_name = models.CharField(max_length=30, blank=True, null=True)
    last_name = models.CharField(max_length=30, blank=True, null=True)
    dob = models.DateField(blank=True, null=True)
    gender = models.CharField(max_length=130, blank=True, null=True)
    description = models.CharField(max_length=250, blank=True)
    url = models.URLField(max_length=250)

    # Relations
    followers = models.ManyToManyField('self', blank=True)
    following = models.ManyToManyField('self', blank=True)
    friends = models.ManyToManyField('self', blank=True)

    # Related Objects
    # images
    # messages / posts
    #

    # Metadata
    created = models.DateTimeField(auto_now_add=True)
    updated = models.DateTimeField(auto_now=True)
    deleted = models.BooleanField(default=False)

    @property
    def full_name(self):
        return f'{self.first_name} {self.middle_name} {self.last_name}'

    def __str__(self):
        return self.full_name


class Message(models.Model):
    profile = models.ForeignKey(Profile, on_delete=models.DO_NOTHING, null=True, blank=True)

    hash = models.CharField(max_length=250, db_index=True, unique=True)
    timestamp = models.DateTimeField(blank=True, null=True)
    subject = models.CharField(max_length=130, blank=True, null=True)
    text = models.CharField(max_length=130, blank=True, null=True)
    html = models.CharField(max_length=130, blank=True, null=True)

    replies = models.ManyToManyField('self', blank=True)
    reactions = models.IntegerField(default=0)

    # Metadata
    created = models.DateTimeField(auto_now_add=True)
    updated = models.DateTimeField(auto_now=True)
    deleted = models.BooleanField(default=False)

    def __str__(self):
        return f'{self.subject}'





