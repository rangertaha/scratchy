from django.db import models


class NationalID(models.Model):
    NID_TYPE = (
        ('SSN', 'Social Security Number'),
        ('PN', 'Passport Number'),
    )
    number = models.CharField(max_length=60)
    type = models.CharField(max_length=10, choices=NID_TYPE)


class Name(models.Model):
    first = models.CharField(max_length=30)
    middle = models.CharField(max_length=30)
    last = models.CharField(max_length=30)


class Email(models.Model):
    address = models.CharField(max_length=130)
    password = models.CharField(max_length=130)


class Person(models.Model):
    name = models.ForeignKey(Name, on_delete=models.CASCADE)
    aliases = models.ManyToManyField(Name)
    ids = models.ManyToManyField(NationalID)
    emails = models.ManyToManyField(Email)

    # dob = ""
    # usernames = []

